//! NotifyReboot: a notification that offers a restart, with a button for it.
//!
//! Only after a run that went through, and once it is over: a restart in the
//! middle of an update would cut it in half, and one after a failed update
//! may not come up again. So a later update that fails takes it back. Until
//! the computer restarts, whoever logs in gets it too.
//!
//! A button only works while the program that sent the message still runs.
//! So the message has a process of its own in each session (`_restart-notice`),
//! which stays as long as the message does. The user's service manager starts
//! it: what the update starts itself ends together with the update.

use crate::config::{Config, Reboot};
use crate::i18n::tr;
use crate::notify::{self, Urgency};
use crate::paths::{PACMAN_LOCK, self_exe};
use crate::{proc, reboot, state, status, users};
use futures_util::StreamExt;
use std::path::Path;
use std::process::Command;
use std::time::Duration;
use zbus::fdo::RequestNameFlags;

/// Holds the boot the restart became due in, and why. A restart by any means
/// takes it back that way.
const KEY: &str = "restart_notice";
/// One notice per session. A newer one takes the name, and the older one goes.
const BUS_NAME: &str = "io.github.loonixtools.CachyAutoUpdate.RestartNotice";
const RESTART: &str = "restart";

#[derive(Clone, Copy, Debug, PartialEq)]
enum Why {
    Kernel,
    Update,
}

fn record(why: Why, boot: &str) -> String {
    format!("{boot} {}", if why == Why::Kernel { "kernel" } else { "update" })
}

fn parse(text: &str, boot: &str) -> Option<Why> {
    match text.split_once(' ')? {
        (b, "kernel") if b == boot => Some(Why::Kernel),
        (b, "update") if b == boot => Some(Why::Update),
        _ => None,
    }
}

/// What the notice says after a run, and whether to show it again: not when
/// the run brought nothing new.
fn after(mode: Reboot, ok: bool, installed: u64, kernel: bool, before: Option<Why>) -> Option<(Why, bool)> {
    if !ok || !reboot::wanted(mode, installed, kernel, before.is_some()) {
        return None;
    }
    let why = if kernel { Why::Kernel } else { Why::Update };
    Some((why, installed > 0 || before != Some(why)))
}

/// Whether the setting still wants a notice that waits for the next login.
fn offered(mode: Reboot, why: Why) -> bool {
    match mode {
        Reboot::Never => false,
        Reboot::Needed => why == Why::Kernel,
        Reboot::Always => true,
    }
}

fn mode(cfg: &Config) -> Reboot {
    if cfg.notifications { cfg.notify_reboot } else { Reboot::Never }
}

fn due() -> Option<Why> {
    parse(&state::read(KEY)?, &reboot::boot_id())
}

/// Whether the last run went through. One that was cut off did not get to take
/// the notice back.
fn went_through() -> bool {
    state::read_or("last_result", "") == "ok"
}

/// The last thing a run does.
pub fn after_run(cfg: &Config, ok: bool, installed: u64, kernel: bool) {
    let before = due();
    match after(mode(cfg), ok, installed, kernel, before) {
        Some((why, show)) => {
            let _ = state::write(KEY, &record(why, &reboot::boot_id()));
            if show {
                start_in_sessions();
            }
        }
        None => {
            state::clear(KEY);
            // It may still be on screen from an earlier run.
            if before.is_some() {
                start_in_sessions();
            }
        }
    }
}

fn start_in_sessions() {
    for user in users::session_users() {
        proc::quiet(
            users::as_user(&user, "systemd-run")
                .args(["--user", "--quiet", "--collect"])
                .arg(self_exe())
                .arg("_restart-notice"),
        );
    }
}

/// `_restart-notice`, run as the user: shows the notice if a restart is due,
/// and waits for what they do with it. Else takes back one that is on screen.
pub fn main() -> i32 {
    if !went_through() || !due().is_some_and(|why| offered(mode(&Config::load()), why)) {
        notify::block_on(async { take_over(&zbus::Connection::session().await.ok()?).await });
        return 0;
    }
    let Ok(rt) = tokio::runtime::Builder::new_current_thread().enable_all().build() else { return 1 };
    match rt.block_on(ask()) {
        Some(true) => restart(),
        Some(false) => 0,
        None => 1,
    }
}

/// Takes the name, so the notice that is on screen goes.
async fn take_over(conn: &zbus::Connection) -> Option<()> {
    let flags =
        RequestNameFlags::ALLOW_REPLACEMENT | RequestNameFlags::REPLACE_EXISTING | RequestNameFlags::DO_NOT_QUEUE;
    conn.request_name_with_flags(BUS_NAME, flags).await.ok()?;
    Some(())
}

/// Shows the notice. True once its button is clicked, false when it is
/// dismissed or a newer one takes over, None when it could not be shown.
async fn ask() -> Option<bool> {
    let show = async {
        let conn = zbus::Connection::session().await.ok()?;
        let bus = zbus::fdo::DBusProxy::new(&conn).await.ok()?;
        let lost = bus.receive_name_lost().await.ok()?;
        take_over(&conn).await?;
        // Listens before it asks, so no click is missed.
        let rule = zbus::MatchRule::builder()
            .msg_type(zbus::message::Type::Signal)
            .interface(notify::SERVER)
            .path(notify::SERVER_PATH)
            .build()
            .ok()?;
        let signals = zbus::MessageStream::for_match_rule(rule, &conn, None).await.ok()?;
        let body = match due()? {
            Why::Kernel => "A restart is recommended to finish a kernel update.",
            Why::Update => "A restart is recommended to finish the update.",
        };
        let button = [RESTART, tr("Restart now")];
        // Until dismissed: the computer still needs a person.
        let id = notify::post(&conn, Urgency::Normal, true, tr("Restart recommended"), tr(body), &button).await?;
        Some((conn, lost, signals, id))
    };
    let (conn, mut lost, mut signals, id) = tokio::time::timeout(Duration::from_secs(15), show).await.ok()??;
    loop {
        tokio::select! {
            _ = lost.next() => {
                notify::withdraw(&conn, id).await;
                return Some(false);
            }
            signal = signals.next() => {
                // The session is over.
                let Some(signal) = signal else { return Some(false) };
                let Ok(signal) = signal else { continue };
                let body = signal.body();
                match signal.header().member().map(|m| m.as_str()) {
                    Some("ActionInvoked") if body.deserialize::<(u32, &str)>().is_ok_and(|a| a == (id, RESTART)) => {
                        return Some(true);
                    }
                    Some("NotificationClosed") if body.deserialize::<(u32, u32)>().is_ok_and(|c| c.0 == id) => {
                        return Some(false);
                    }
                    _ => {}
                }
            }
        }
    }
}

/// Restarts the computer, as the person at it asked.
fn restart() -> i32 {
    // The message may have been up for days, and an update can run by now, or
    // somebody's own pacman. It is finished first, like Update and restart does.
    let mut run: Option<i32> = None;
    let mut updating = || {
        // The process, not only status::running(): it holds off a restart to
        // its end.
        run = run.filter(|&pid| proc::alive(pid)).or_else(status::running);
        run.is_some() || Path::new(PACMAN_LOCK).exists()
    };
    if updating() {
        let (title, body) = (tr("Installing updates"), tr("The computer restarts when the update is done."));
        notify::desktop_notify(Urgency::Normal, false, title, body);
        while updating() {
            std::thread::sleep(Duration::from_secs(1));
        }
        std::thread::sleep(Duration::from_secs(1));
    }
    // Cancelled, or it went wrong, now or since the message came: no restart,
    // the desktop says why.
    if !went_through() {
        return 0;
    }
    if plasma_restart() || proc::quiet(Command::new("systemctl").arg("reboot")) { 0 } else { 1 }
}

/// Lets Plasma end the session first, so programs can ask about unsaved work.
/// False where that is not possible: on another desktop.
fn plasma_restart() -> bool {
    const SHUTDOWN: &str = "org.kde.Shutdown";
    if !std::env::var("XDG_CURRENT_DESKTOP").is_ok_and(|d| d.split(':').any(|d| d == "KDE")) {
        return false;
    }
    let asked = notify::block_on(async {
        let conn = zbus::Connection::session().await?;
        conn.call_method(Some(SHUTDOWN), "/Shutdown", Some(SHUTDOWN), "logoutAndReboot", &()).await
    });
    // No answer in time still means that Plasma is at it.
    asked.is_none_or(|r| r.is_ok())
}

#[cfg(test)]
mod tests {
    use super::*;
    use Reboot::{Always, Needed, Never};

    #[test]
    fn follows_the_setting() {
        assert_eq!(after(Never, true, 5, true, None), None);
        assert_eq!(after(Needed, true, 5, false, None), None);
        assert_eq!(after(Needed, true, 5, true, None), Some((Why::Kernel, true)));
        assert_eq!(after(Always, true, 5, true, None), Some((Why::Kernel, true)));
        assert_eq!(after(Always, true, 5, false, None), Some((Why::Update, true)));
        assert_eq!(after(Always, true, 0, false, None), None);
    }

    #[test]
    fn a_run_that_did_not_go_through_offers_no_restart() {
        assert_eq!(after(Always, false, 5, true, None), None);
        assert_eq!(after(Needed, false, 5, true, Some(Why::Kernel)), None);
    }

    #[test]
    fn a_run_with_nothing_new_does_not_repeat_it() {
        // Still due, for the next login, but not on screen again.
        assert_eq!(after(Needed, true, 0, true, Some(Why::Kernel)), Some((Why::Kernel, false)));
        assert_eq!(after(Always, true, 0, false, Some(Why::Update)), Some((Why::Update, false)));
        // More came: say it again.
        assert_eq!(after(Needed, true, 3, true, Some(Why::Kernel)), Some((Why::Kernel, true)));
        // Somebody updated the kernel by hand, and the run finds out.
        assert_eq!(after(Needed, true, 0, true, None), Some((Why::Kernel, true)));
        assert_eq!(after(Always, true, 0, true, Some(Why::Update)), Some((Why::Kernel, true)));
    }

    #[test]
    fn a_waiting_notice_follows_a_changed_setting() {
        assert!(!offered(Never, Why::Kernel));
        assert!(offered(Needed, Why::Kernel) && !offered(Needed, Why::Update));
        assert!(offered(Always, Why::Kernel) && offered(Always, Why::Update));
    }

    #[test]
    fn a_restart_takes_it_back() {
        let line = record(Why::Update, "boot-1");
        assert_eq!(parse(&line, "boot-1"), Some(Why::Update));
        assert_eq!(parse(&record(Why::Kernel, "boot-1"), "boot-1"), Some(Why::Kernel));
        assert_eq!(parse(&line, "boot-2"), None);
        assert_eq!(parse("", ""), None);
        assert_eq!(parse("boot-1", "boot-1"), None);
    }
}
