cachy-auto-update(1)

# NAME

cachy-auto-update - unattended background updates for CachyOS

# SYNOPSIS

*cachy-auto-update* [_command_] [_options_]

*cachy-auto-update-gui* [--tray] [--pane _name_]

# DESCRIPTION

*cachy-auto-update* keeps a CachyOS machine current without anybody having to
think about it: repository packages, AUR packages, Flatpaks and AppImages are
updated in the background, with no password prompt and no terminal.

Run without a command on a desktop it opens the window (*cachy-auto-update-gui*).
It shows how things stand, has an *Update now* button, and covers every
setting, so the configuration file never has to be edited by hand. Every change
is written at once. Changing a setting needs root: the window asks through
*pkexec*(1), which wants the administrator password once and then keeps it for a
few minutes. Without a desktop it prints the status and a short help.

The actual work is done by a systemd system service. The timer ticks hourly;
whether a tick does anything is decided by _UpdateInterval_ (weekly by default).
A run that is postponed (low battery, a game running, somebody else using
pacman) is simply retried at the next tick.

_UpdateHours_ limits when an update may start, in local time: _any_ (the
default), or from-until in whole hours, such as _3-6_ or _22-6_. A due update
waits for these hours. So that it still lands in them every time, it may come
up to half a day early. *Update now* works at any time.

# COMMANDS

*enable*
	Turn automatic updates on and enable the systemd timer.

*disable*
	Turn automatic updates off and stop the timer.

*notifications* on|off
	Turn desktop notifications on or off.

*status*
	Show the current state plus an evaluation of every condition that can
	postpone a run. This is the first thing to look at when the updater
	appears to be doing nothing.

*run* [--force] [--dry-run] [--then poweroff|reboot]
	Update now. *--force* skips the interval, battery and gaming checks;
	*--dry-run* lists what would be updated and changes nothing. The check
	for another running package manager is never skipped. *--then* shuts
	down or restarts the computer once the update is done, even after a
	problem, but not after *Cancel*. It implies *--force*.

*log* [-n _num_] [-f] [-a]
	Show the log of the last run. *-a* shows the rolling log instead, *-f*
	follows it.

*config* [list | get _key_ | set _key_ _value_]
	Show or change a setting. Only known keys and values of the right shape
	are taken. Settings that change something outside the file (_Enabled_,
	_TrayIcon_, _CachyUpdate_, _RebootNotification_) take effect at once.

*-h*, *--help*
	Show a short help text.

*-V*, *--version*
	Show the version.

# CONDITIONS

Before anything is installed, a run is postponed when:

- the battery is below _MinBatteryPercent_ (ignored on mains power, and on
  machines without a battery);
- _RequireAC_ is set and the machine is not plugged in;
- a game is running, detected via GameMode, a list of known game processes, or
  an application holding a blocking idle inhibitor;
- pacman's database is locked, or pacman, yay, paru, pamac or a similar tool is
  running.

The last check is what keeps *cachy-auto-update* out of the way of manual
package management. It cannot work in the other direction: if a manual pacman
run starts while an update is already in flight, that run will report the usual
locked-database error.

# HOW UPDATES ARE APPLIED

Repository packages are updated with *pacman -Syu --noconfirm*, but only after
*checkupdates*(8) has confirmed there is something to do, so on a quiet day
pacman's lock is never taken at all.

A package that has to replace another one is handled silently. If pacman would
stop to ask whether a conflicting package may be removed, the transaction is
retried once with that question answered affirmatively, unless
_AutoResolveConflicts_ is turned off. Files on disk that collide with a package
are *not* forced. That stays a human decision. A signature failure triggers one
keyring refresh and one retry. A package whose update would break an installed
package, mostly an AUR package that has not caught up, is held back, and the
rest is updated. Once the AUR has a new version of that package, both are
updated together. Should its build fail, the held package goes back to the
version in the package cache, so nothing is left broken. Any other failure,
mostly a mirror that was down, gets one more try with fresh package databases.

AUR packages are built and installed as the locked *cachy-auto-update* system
account, because *makepkg*(8) refuses to run as root. That account has no
password and no shell. Through _/etc/sudoers.d/cachy-auto-update_ it is allowed
to invoke *pacman* without one. No user password is ever stored anywhere.

An AUR package that fails to build is held back, and all the others are still
updated. Some packages can never build on their own, for example one that needs
a file downloaded by hand. A held package is tried again when the AUR has a new
version of it, or after three days. Held packages are shown in the window and in
*cachy-auto-update status*.

After each run, _CleanAURCache_ removes build leftovers from the caches of
paru, yay and Shelly, for the build account and for every user: built packages,
downloaded sources, and the _src/_ and _pkg/_ build folders. PKGBUILDs, patches
and git data stay. It runs as the owner of each cache, and not while one of
those helpers is running.

Flatpak system installations are updated directly as root, user installations
inside each user's own account. When an update fails, the installation is
checked with *flatpak repair* and the update is tried once more. If that fails
too, each app is updated on its own, and an app that still fails is held back.
AppImages are updated through Gear Lever, for users with a graphical session,
and AppImages whose application is currently running are skipped.

A kernel update that makes a restart necessary is reported by
*cachy-auto-update status*, the window, and a notification at the end of the run
(see *RESTART NOTICE*). The machine is not restarted automatically unless
_AutoReboot_ asks for it (see *AUTOMATIC RESTART*).

# RESTART NOTICE

_NotifyReboot_ offers a restart in a notification, with a *Restart now* button.
_needed_ (the default) does so after an update that changed the kernel,
_always_ after every update that installed something, _no_ never.

The notice comes at the very end of a run that went through. The running kernel
loses its module tree as soon as pacman unpacks the new one, but AUR packages
and Flatpaks are still to come at that point, and a restart would cut the run
short. A run that failed or was cancelled offers no restart.

It stays until it is dismissed. While the restart is still due, it is shown
again at the next login. On Plasma, *Restart now* ends the session first, so
programs can ask about unsaved work. Other desktops restart right away. If an
update is running at the time of the click, or pacman started by hand, the
restart waits for it.

An update that fails or is cancelled takes the notice back, and drops a restart
that waits for it. The next one that goes through offers it again.

# AUTOMATIC RESTART

With _AutoReboot_ the computer restarts by itself after an update. It is _no_
by default. _needed_ restarts after an update that changed the kernel, _always_
after every update that installed something. A homelab or a server is the
typical case.

The restart is careful about the people using the machine:

- It only follows a run that went through. A run that failed, was cancelled or
  was interrupted drops a planned restart.
- It waits while anybody is logged in to the desktop, because a restart would
  end their session and lose what is not saved. Each hourly tick looks again,
  so it happens once everybody has logged out. The window and
  *cachy-auto-update status* say that a restart is planned.
- It waits while pacman or another package manager is running.
- It is planned with *shutdown*(8), two minutes ahead. Everybody on a terminal
  or over SSH gets a message, nobody new can log in until then, and
  *sudo shutdown -c* stops it. A restart stopped that way is not planned again
  until the next update asks for one.

No update starts while a restart is on its way.

# OTHER UPDATE NOTICES

While automatic updates are on, two things CachyOS ships are switched off, with
no question asked:

- *cachy-update*: its tray icon and its daily "updates available" check. This
  tool installs those updates itself and has its own tray icon. The timer
  _arch-update.timer_ is disabled for each user, and the tray is hidden with a
  _Hidden=true_ entry in the user's own autostart folder.
- The "Reboot recommended" notice of _cachyos-hooks_. It pops up as soon as a
  kernel or driver is unpacked, in the middle of the run. pacman takes a link to
  _/dev/null_ in _/etc/pacman.d/hooks_ over the hook of the same name.
  _NotifyReboot_ has a notice that waits for the end of the run.

_CachyUpdate_ and _RebootNotification_ turn them back on, and so does
*disable*. Only what this tool changed is undone. Each run checks again, so a
user who logs in later, or a cachy-update installed later, is covered too.

# PROGRESS

For as long as a run is working, the notification area carries a live progress
entry: the step being performed, how many items it has got through, an overall
percentage, and the package currently being unpacked under "Details". This is a
job in the sense of *org.kde.JobViewServer*, the same mechanism a file manager
uses while copying, rather than a notification. That is what makes it a bar
instead of a line of text. The desktop pops it up as it opens, so it follows
_NotifyOnStart_ and is not shown when that is off.

With _MinimizeProgress_ the entry stays in the notification area and does not
pop up. Plasma has no such switch for a single job, so this sets "Show popups"
for CachyOS Auto-Update in each user's notification settings (_plasmanotifyrc_).
The option owns that setting: it is set again on every run. The other
notifications carry no desktop entry and are not affected.

The desktop withdraws a job as soon as the D-Bus connection that requested it
closes, so a helper process (this program again, as that user) runs inside each
graphical session for the duration of the update and holds that connection
open. On a desktop with no job interface there is no progress entry and nothing
else is affected. The window shows the same bar, from
_/run/cachy-auto-update/progress_.

A repository upgrade is four steps on the bar: working out the upgrade,
fetching it, unpacking it, and the hooks that run afterwards. Between "Starting
full system upgrade" and the transaction it eventually prepares, pacman prints
nothing at all, and on a large backlog that silence runs to minutes; that
stretch therefore carries a label of its own and deliberately no item count,
because a counter frozen at "0 of 161" reads as a stuck update.

How much of the bar a step gets follows the work this run really has. Each step
is weighed in seconds: the download by its size and by how fast the line was on
the last run, unpacking and the hooks by the number of packages, Flatpak apps
by how many are pending, and each AUR package by how long it took to build the
last times. AUR and Flatpak are looked at while *checkupdates*(8) runs, so the
shares are right from the start. The bar never jumps when the plan changes.
The steps still to do share what is left of it.

Expanding "Details" shows the last five lines of the run log as they are
written, alongside the package currently being worked on. The percentage says
the update is alive; these lines say what it is alive doing, which matters most
during the stretches that have nothing countable to report, above all an AUR
package being compiled. The job interface carries exactly two description
fields, so those are the two things shown.

A step that turns out to have no work is dropped from the bar: a run with
everything already in the cache has no download step, and the same applies to
AUR with nothing pending, or a machine with no Flatpaks installed.

The download goes by the bytes that have arrived in pacman's download folder,
against the size pacman announced. Unpacking is counted a line at a time, from
"upgrading foo...". pacman's output is line-buffered through *stdbuf*(1) so
those lines arrive as they happen. Writing to a log rather than a terminal,
libc would otherwise release them in 4KB blocks, around a hundred and sixty
packages at a time. AUR packages are counted as pacman installs them. Work
that cannot be counted (a build, the hooks, a Flatpak) moves the bar by the
clock: evenly up to 90% of its share when the expected time is up, then slower
and slower. On the desktop a jump in the numbers shows as a short slide.

# TRAY ICON

With _TrayIcon_ (on by default) every graphical session gets an icon in the
system tray. It shows whether updates are waiting. It looks for them two
minutes after login and then once a day, with *checkupdates*(8), the AUR's web
interface and *flatpak*(1). The day is counted by the clock, so it also passes
while the computer sleeps. The icon looks again whenever pacman has finished
installing something, so it is right after an update by hand too. Looking only
counts. Nothing is installed before the next update is due.
Ignored and held packages are not counted. Its tooltip says when the last
update was and when the next one is due.

A click on the icon installs the updates, like *Update now*. While an update
runs, it opens the window on the log instead. A middle click opens the log too.

The menu (right click) has *Update now*, *Update and shut down*, *Update and
restart*, *Check for updates*, *Show log* and *Settings*. *Update now*, here or
in the window, starts _cachy-auto-update-now.service_, which runs like a
forced *run*, and the progress bar shows how far it is, even where
_NotifyOnStart_ or _MinimizeProgress_ would keep it out of the way. *Update
and shut down* and *Update and restart* (in the window, behind the arrow next
to *Update now*) start _cachy-auto-update-now@poweroff.service_ and
_cachy-auto-update-now@reboot.service_, which run *run --now --then*. A polkit
rule lets the person at the computer start these units without a password.

The icon and the window are one program, *cachy-auto-update-gui*, started at
login with *--tray*. Closing the window keeps the icon. Turning _TrayIcon_ off
removes the icon at once; the program then ends with its window.

# CANCEL AND PAUSE

The progress entry has a *Cancel* and a *Pause* button. Neither ever stops
pacman while it installs.

- While pacman syncs and downloads, a click stops it at once.
- Once pacman checks and installs, the click takes effect when that is done.
  For a cancel a notification says so, because the desktop removes the progress
  entry two seconds after the click.
- An AUR build stops at once, unless paru is installing at that moment. Then it
  stops right after.
- A Flatpak update stops at once. An AppImage update finishes first.

On resume the stopped step runs again. What was already downloaded stays in
the cache. After a cancel a notification says the computer can be switched off.
The run does not count as done, so the next hourly check starts it again.

# HOW LONG NOTIFICATIONS STAY

A message that reports the machine still needing a person stays on screen
until it is dismissed. For example: an update that failed, a package database
left locked, packages that had to be held back, or a restart that is due. A
message like that is only worth sending if it is still there when somebody comes
back to the machine.

Everything else times out by itself, an update that simply worked included.
Nothing should have to be clicked away for having gone right.

This is set per message rather than left to the notification daemon. Daemons do
keep critical-urgency messages up, and the specification asks them to, but that
is a recommendation, it does not cover the normal-urgency messages here that
still need somebody to act, and urgency separately governs sound and whether
do-not-disturb is overridden.

Where nobody is logged in the message is spooled and delivered at the next
login, with the same distinction preserved.

# INTERRUPTED UPDATES

Before a transaction starts, a notification says an update is running and asks
for the machine to be left on. It is withdrawn again when the result arrives,
so one bubble is used rather than two.

While a transaction is running, *cachy-auto-update* holds a
*systemd-inhibit*(1) lock on _sleep_ and _shutdown_ in blocking mode, so a
suspend, a lid close or a normal shutdown request cannot cut it short.

What a user sees when they try anyway is worth knowing: logind refuses the
request and falls back to the polkit action
_org.freedesktop.login1.power-off-ignore-inhibit_, which is _auth_admin_keep_,
so the desktop presents an administrator password prompt reading "Power off the
system while an application is inhibiting this". That string is shipped
untranslated by systemd and does not mention updates, and no KDE dialog
explains the situation either. Only *systemctl*(1) names the inhibitor and its
reason. Hence the notification. To switch off right away, click *Cancel* on
the progress entry (see *CANCEL AND PAUSE*).

A hard power-off (holding the power button, or losing mains power) is not
preventable. On the next run a leftover _/var/lib/pacman/db.lck_ is removed if
it is older than the current boot, since no process able to hold it can still
exist; the upgrade is then repeated and pacman reinstalls whatever was caught
half-written. A lock file that is unheld but was created during the current
boot is reported rather than removed, because there is no way to prove it is
abandoned.

Without that recovery a single power cut would leave a lock that makes every
subsequent run defer, silently stopping updates for good.

On Btrfs with *snapper*(8) and *snap-pac*, each pacman transaction is bracketed
by a pre and post snapshot, so a broken upgrade remains rollbackable.

# FILES

_/etc/cachy-auto-update/cachy-auto-update.conf_
	Configuration. See the comments in the file itself for every option.

_/etc/sudoers.d/cachy-auto-update_
	Lets the build account call pacman without a password.

_/usr/share/polkit-1/rules.d/cachy-auto-update.rules_
	Lets the person at the computer start an update from the tray icon.

_/usr/share/polkit-1/actions/io.github.loonixtools.cachy-auto-update.policy_
	Lets the window change settings through *pkexec*(1).

_/var/log/cachy-auto-update/last-run.log_
	Full output of the most recent run.

_/var/log/cachy-auto-update/cachy-auto-update.log_
	Rolling log across runs.

_/var/lib/cachy-auto-update/_
	State: timestamps, counters, queued notifications.

# SEE ALSO

*pacman*(8), *checkupdates*(8), *paru*(8), *yay*(8), *flatpak*(1),
*systemd.timer*(5), *shutdown*(8)

# AUTHOR

Felitendo. Source and bug reports:
https://github.com/LoonixTools/cachy-auto-update
