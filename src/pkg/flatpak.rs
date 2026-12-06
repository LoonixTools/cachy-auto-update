//! Flatpak.
//!
//! System installs are updated directly as root. Flatpak's polkit rule only
//! allows an active, local subject in the wheel group, none of which a service
//! is; as root, polkit is never asked. Per-user installs live in the user's
//! home and are updated as that user.

use crate::config::Config;
use crate::control::{Control, Kind};
use crate::progress::{FLATPAK_SECONDS, Progress};
use crate::users::{self, User};
use crate::{log, proc};
use std::process::Command;
use std::time::Duration;

fn lines(out: Option<proc::Output>) -> Vec<String> {
    out.filter(|o| o.ok())
        .map(|o| o.stdout.lines().map(str::trim).filter(|l| !l.is_empty()).map(String::from).collect())
        .unwrap_or_default()
}

/// The refs with an update, such as `app/org.foo.Bar/x86_64/stable`.
pub fn pending_system() -> Vec<String> {
    lines(proc::run("flatpak", &["remote-ls", "--system", "--updates", "--columns=ref"], Duration::from_secs(300)))
}

fn pending_user(u: &User) -> Vec<String> {
    let mut cmd = users::as_user(u, "flatpak");
    cmd.args(["remote-ls", "--user", "--updates", "--columns=ref"]);
    lines(proc::output(&mut cmd, Duration::from_secs(300)))
}

/// The app in a ref: `org.foo.Bar`.
fn app(r: &str) -> String {
    r.split('/').nth(1).unwrap_or(r).to_string()
}

fn has_user_install(u: &User) -> bool {
    std::path::Path::new(&u.home).join(".local/share/flatpak").is_dir()
}

/// System and user apps pending. Only for the bar.
pub fn forecast() -> (u64, u64) {
    let mine = users::human_users().iter().filter(|u| has_user_install(u)).map(|u| pending_user(u).len() as u64).sum();
    (pending_system().len() as u64, mine)
}

/// The next part on the bar: this many apps, from now. Flatpak prints
/// nothing countable, so the bar goes by the clock.
fn part(progress: &Progress, step: &'static str, n: u64) {
    progress.weigh(step, n * FLATPAK_SECONDS);
    progress.step(step, "Updating Flatpak apps", n);
    progress.tick_start(1, None);
}

/// A Flatpak command that Cancel and Pause can stop. After a pause it runs
/// again, and ostree keeps what it had fetched.
fn run(progress: &Progress, control: &Control, mk: &dyn Fn() -> Command) -> bool {
    loop {
        if control.run(progress, Kind::Flatpak, None, &mut mk(), None).is_some_and(|s| s.success()) {
            return true;
        }
        if control.stopped() && control.wait(progress) {
            continue;
        }
        return false;
    }
}

/// After a failed update: repair the install, then the caller tries once
/// more. A half-pulled object in the repo is the usual cause. False when
/// trying again is pointless.
fn repair(progress: &Progress, control: &Control, mut cmd: Command) -> bool {
    if control.cancelled() {
        return false;
    }
    log::info("Repairing the Flatpak installation and retrying");
    control.run(progress, Kind::Flatpak, None, &mut cmd, None);
    !control.cancelled()
}

/// When the whole update fails even after a repair: each ref on its own. One
/// app its remote cannot give, say because it went back to an older version,
/// must not keep the others from updating. Returns how many went through and
/// the apps that did not.
fn one_by_one(progress: &Progress, control: &Control, refs: &[String], mk: &dyn Fn() -> Command) -> (u64, Vec<String>) {
    let (mut done, mut stuck) = (0, Vec::new());
    for r in refs {
        if control.cancelled() {
            break;
        }
        if run(progress, control, &|| {
            let mut c = mk();
            c.arg(r);
            c
        }) {
            done += 1;
        } else if !control.cancelled() {
            log::warn(format!("Could not update {}, skipping it", app(r)));
            stuck.push(app(r));
        }
    }
    (done, stuck)
}

/// What the Flatpak step did.
#[derive(Default)]
pub struct Outcome {
    pub count: u64,
    /// Apps that failed on their own and were skipped.
    pub held: Vec<String>,
}

/// An app that fails is held back and never stops the rest of the run.
pub fn update(cfg: &Config, progress: &Progress, control: &Control) -> Outcome {
    if !proc::have("flatpak") {
        progress.drop_steps(&["flatpak", "userflatpak"]);
        return Outcome::default();
    }
    let mut out = Outcome::default();
    progress.step("flatpak", "Updating Flatpak apps", 0);

    // Fresh appstream data first, so remote-ls sees current versions.
    progress.tick_start(1, None);
    run(progress, control, &|| {
        let mut c = Command::new("flatpak");
        c.args(["update", "--appstream", "--system", "--noninteractive"]);
        c
    });
    progress.tick_stop();
    if control.cancelled() {
        return out;
    }

    let system_update = || {
        let mut c = Command::new("flatpak");
        c.args(["update", "--system", "--noninteractive", "--assumeyes"]);
        c
    };
    let pending = pending_system();
    let n = pending.len() as u64;
    if n > 0 {
        log::info(format!("Updating {n} system Flatpak(s)"));
        part(progress, "flatpak", n);
        let mut repair_cmd = Command::new("flatpak");
        repair_cmd.args(["repair", "--system"]);
        let done = run(progress, control, &system_update)
            || (repair(progress, control, repair_cmd) && run(progress, control, &system_update));
        if done {
            out.count += n;
        } else if !control.cancelled() {
            log::info("Updating the system Flatpaks one by one");
            let (done, stuck) = one_by_one(progress, control, &pending, &system_update);
            out.count += done;
            out.held.extend(stuck);
        }
        progress.tick_stop();
        if control.cancelled() {
            return out;
        }
        progress.item(n, n);
    } else {
        log::info("No system Flatpak updates pending");
    }

    for user in users::human_users() {
        if control.cancelled() {
            return out;
        }
        if !has_user_install(&user) {
            continue;
        }
        let pending = pending_user(&user);
        let n = pending.len() as u64;
        if n == 0 {
            continue;
        }
        log::info(format!("Updating {n} user Flatpak(s) for {}", user.name));
        part(progress, "userflatpak", n);
        let update = || {
            let mut c = users::as_user(&user, "flatpak");
            c.args(["update", "--user", "--noninteractive", "--assumeyes"]);
            c
        };
        let mut repair_cmd = users::as_user(&user, "flatpak");
        repair_cmd.args(["repair", "--user"]);
        let done = run(progress, control, &update)
            || (repair(progress, control, repair_cmd) && run(progress, control, &update));
        if done {
            out.count += n;
        } else if !control.cancelled() {
            log::info(format!("Updating the user Flatpaks of {} one by one", user.name));
            let (done, stuck) = one_by_one(progress, control, &pending, &update);
            out.count += done;
            out.held.extend(stuck);
        }
        progress.tick_stop();
        if control.cancelled() {
            return out;
        }
        progress.item(n, n);
    }

    // Unused runtimes are Flatpak's orphans. Removing them removes installed
    // software, so it goes with RemoveOrphans, not CleanCache.
    if cfg.remove_orphans && !control.cancelled() {
        log::run_logged(Command::new("flatpak").args(["uninstall", "--system", "--unused", "--noninteractive", "--assumeyes"]));
    }
    out.held.sort();
    out.held.dedup();
    out
}
