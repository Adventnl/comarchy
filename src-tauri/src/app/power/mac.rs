use super::{Shutdown, ShutdownStatus};
use crate::{
    app::{
        program_output::Programs,
        session_events::{Job, Running, RunningSession},
    },
    codex::{CodexManager, Status},
    platform::process::run_with_timeout,
    pty::PtyManager,
};
use std::{
    process::{Child, Command, Stdio},
    sync::atomic::Ordering,
    thread,
    time::{Duration, Instant},
};
use tauri::{AppHandle, Manager};

const COUNTDOWN: Duration = Duration::from_secs(120);
const POLL_INTERVAL: Duration = Duration::from_secs(1);

pub(super) fn monitor(app: AppHandle, generation: u64) {
    if let Err(message) = run(&app, generation) {
        let shutdown = app.state::<Shutdown>();
        let mut state = shutdown.state.lock().unwrap();
        if state.generation == generation {
            app.state::<CodexManager>().set_unattended(false);
            state.publish(&app, ShutdownStatus::Failed { message });
        }
    }
}

fn run(app: &AppHandle, generation: u64) -> Result<(), String> {
    let shutdown = app.state::<Shutdown>();
    let running = app.state::<Running>();
    let cancelled = || {
        running.quit.load(Ordering::Acquire)
            || shutdown.state.lock().unwrap().generation != generation
    };
    if cancelled() {
        return Ok(());
    }
    let mut awake = KeepAwake::start()?;
    app.state::<CodexManager>().steer_active_unattended();
    if cancelled() {
        return Ok(());
    }
    system_events("get name", Duration::from_secs(90))?;

    let ptys = app.state::<PtyManager>();
    let mut countdown = Countdown::default();
    loop {
        if cancelled() {
            return Ok(());
        }
        awake.check()?;
        if let (Ok(_operation), Ok(_input)) =
            (running.operations.try_lock(), running.input.try_write())
        {
            let has_shell = running
                .sessions
                .lock()
                .unwrap()
                .values()
                .any(|session| matches!(session.job, Job::Shell));
            let processes = has_shell.then(shell_processes);
            let sessions = running.sessions.lock().unwrap();
            let activity = sessions.values().map(|session| {
                session_activity(session, || {
                    let processes = processes.as_ref()?.as_ref().ok()?;
                    ptys.shell_idle(&session.token, processes)
                })
            });
            let next = countdown.update(
                Instant::now(),
                running.activity.load(Ordering::Relaxed),
                activity.chain(
                    (0..app.state::<Programs>().active()
                        + app
                            .state::<crate::app::android_preview::AndroidPreviews>()
                            .active())
                        .map(|_| Activity::Busy),
                ),
            );
            let mut state = shutdown.state.lock().unwrap();
            if state.generation != generation || running.quit.load(Ordering::Acquire) {
                return Ok(());
            }
            let ready = next == ShutdownStatus::Requested;
            state.publish(app, next);
            if ready {
                break;
            }
        } else {
            countdown = Countdown::default();
            let mut state = shutdown.state.lock().unwrap();
            if state.generation == generation
                && matches!(state.status, ShutdownStatus::Countdown { .. })
            {
                state.publish(app, ShutdownStatus::Waiting { active: 0 });
            }
        }
        thread::sleep(POLL_INTERVAL);
    }

    system_events("shut down", Duration::from_secs(45))?;
    thread::sleep(Duration::from_secs(45));
    Err("Shutdown didn’t finish. Check for apps with unsaved work and try again.".into())
}

#[derive(PartialEq, Eq)]
enum Activity {
    Idle,
    Busy,
    Unverified,
}

fn session_activity(
    session: &RunningSession,
    shell_idle: impl FnOnce() -> Option<bool>,
) -> Activity {
    if session.closing {
        return Activity::Busy;
    }
    match session.job {
        Job::Setup => Activity::Busy,
        Job::Shell => match shell_idle() {
            Some(true) => Activity::Idle,
            Some(false) => Activity::Busy,
            None => Activity::Unverified,
        },
        Job::Codex => match session.state.status {
            Status::Working => Activity::Busy,
            Status::NeedsInput | Status::NeedsApproval => Activity::Idle,
            Status::Idle | Status::Finished if session.state.thread_id.is_some() => Activity::Idle,
            Status::Error if session.state.thread_id.is_some() => {
                if session.state.turn_id.is_some() {
                    Activity::Unverified
                } else {
                    Activity::Idle
                }
            }
            _ => Activity::Unverified,
        },
    }
}

#[derive(Default)]
struct Countdown {
    idle_since: Option<(Instant, u64)>,
}

impl Countdown {
    fn update(
        &mut self,
        now: Instant,
        revision: u64,
        activity: impl Iterator<Item = Activity>,
    ) -> ShutdownStatus {
        let (active, unverified) = activity.fold((0, false), |(active, unverified), session| {
            (
                active + usize::from(session == Activity::Busy),
                unverified || session == Activity::Unverified,
            )
        });
        if active != 0 || unverified {
            self.idle_since = None;
            return if active != 0 {
                ShutdownStatus::Waiting { active }
            } else {
                ShutdownStatus::Blocked
            };
        }
        let (since, previous) = self.idle_since.get_or_insert((now, revision));
        if *previous != revision {
            (*since, *previous) = (now, revision);
        }
        let remaining = COUNTDOWN.saturating_sub(now.duration_since(*since));
        if remaining.is_zero() {
            ShutdownStatus::Requested
        } else {
            ShutdownStatus::Countdown {
                seconds: remaining.as_millis().div_ceil(1000) as u64,
            }
        }
    }
}

fn shell_processes() -> Result<Vec<(libc::pid_t, libc::pid_t)>, String> {
    let output = run_with_timeout(
        Command::new("/bin/ps").args(["-ax", "-o", "pid=,ppid="]),
        "Read terminal processes",
        Duration::from_secs(2),
    )?;
    output
        .lines()
        .map(|line| {
            let mut fields = line.split_whitespace();
            fields
                .next()
                .and_then(|pid| pid.parse().ok())
                .zip(fields.next().and_then(|parent| parent.parse().ok()))
                .ok_or_else(|| "Could not read terminal process IDs.".into())
        })
        .collect()
}

fn system_events(action: &str, timeout: Duration) -> Result<(), String> {
    run_with_timeout(
        Command::new("/usr/bin/osascript")
            .arg("-e")
            .arg(format!("tell application id \"com.apple.systemevents\" to {action}")),
        "macOS shutdown",
        timeout,
    )
    .map(|_| ())
    .map_err(|error| {
        if error.contains("-1743") {
            "Allow Comarchy to control System Events in System Settings → Privacy & Security → Automation, then try again.".into()
        } else {
            format!("macOS couldn’t prepare or complete shutdown. {error}")
        }
    })
}

struct KeepAwake(Child);

impl KeepAwake {
    fn start() -> Result<Self, String> {
        Command::new("/usr/bin/caffeinate")
            .args(["-i", "-w", &std::process::id().to_string()])
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .map(Self)
            .map_err(|error| format!("Couldn’t keep the Mac awake. {error}"))
    }

    fn check(&mut self) -> Result<(), String> {
        match self.0.try_wait() {
            Ok(None) => Ok(()),
            _ => Err("Couldn’t keep the Mac awake. Try again.".into()),
        }
    }
}

impl Drop for KeepAwake {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::codex::LiveState;

    fn terminal(job: Job, status: Status, turn_id: Option<&str>) -> RunningSession {
        RunningSession {
            job,
            token: "terminal".into(),
            state: LiveState {
                status,
                thread_id: Some("thread".into()),
                turn_id: turn_id.map(str::to_owned),
                ..LiveState::default()
            },
            closing: false,
        }
    }

    #[test]
    fn monitors_work_but_treats_questions_as_idle() {
        use Status::*;
        for (status, expected) in [
            (Working, Activity::Busy),
            (NeedsInput, Activity::Idle),
            (NeedsApproval, Activity::Idle),
            (Unknown, Activity::Unverified),
            (Disconnected, Activity::Unverified),
            (Error, Activity::Unverified),
        ] {
            assert!(
                session_activity(&terminal(Job::Codex, status, Some("turn")), || None) == expected
            );
        }
        let mut starting = terminal(Job::Codex, Idle, None);
        starting.state.thread_id = None;
        assert!(session_activity(&starting, || None) == Activity::Unverified);
        assert!(session_activity(&terminal(Job::Setup, Idle, None), || None) == Activity::Busy);
        assert!(
            session_activity(&terminal(Job::Shell, Idle, None), || Some(true)) == Activity::Idle
        );
    }

    #[test]
    fn starts_countdown_after_all_six_are_idle_and_resets_on_new_work() {
        use Activity::*;
        use ShutdownStatus::*;
        let mut countdown = super::Countdown::default();
        let now = Instant::now();
        let mut update = |seconds, revision, sessions: [Activity; 6]| {
            countdown.update(
                now + Duration::from_secs(seconds),
                revision,
                sessions.into_iter(),
            )
        };

        assert!(update(0, 0, [Busy, Idle, Busy, Idle, Idle, Idle]) == Waiting { active: 2 });
        assert!(update(40, 1, [Idle, Idle, Unverified, Idle, Idle, Idle]) == Blocked);
        assert!(update(80, 2, [Idle, Idle, Idle, Idle, Idle, Idle]) == Countdown { seconds: 120 });
        assert!(update(199, 2, [Idle, Idle, Idle, Idle, Idle, Idle]) == Countdown { seconds: 1 });
        assert!(update(200, 3, [Idle, Idle, Idle, Idle, Idle, Idle]) == Countdown { seconds: 120 });
        assert!(update(210, 4, [Idle, Idle, Busy, Idle, Idle, Idle]) == Waiting { active: 1 });
        assert!(update(211, 5, [Idle, Idle, Idle, Idle, Idle, Idle]) == Countdown { seconds: 120 });
        assert!(update(330, 5, [Idle, Idle, Idle, Idle, Idle, Idle]) == Countdown { seconds: 1 });
        assert!(update(331, 5, [Idle, Idle, Idle, Idle, Idle, Idle]) == Requested);
    }

    #[test]
    fn sees_shell_jobs_in_a_real_pty() {
        use crate::pty::Launch;
        use tauri::ipc::{Channel, InvokeResponseBody};
        let ptys = PtyManager::default();
        let root = tempfile::tempdir().unwrap();
        let (written, output) = std::sync::mpsc::channel();
        let channel = Channel::new(move |response| {
            if let InvokeResponseBody::Raw(bytes) = response {
                let _ = written.send(String::from_utf8_lossy(&bytes).into_owned());
            }
            Ok(())
        });
        let launch = Launch {
            program: "/bin/zsh".into(),
            args: vec![
                "-f".into(),
                "-c".into(),
                "print READY; read line; /bin/sleep 10 & print RUNNING; wait".into(),
            ],
            cwd: root.path().into(),
            env: Default::default(),
            rows: 24,
            cols: 80,
        };
        ptys.start("shell".into(), launch, channel, |_| {}).unwrap();
        let wait_for = |text: &str| {
            let start = Instant::now();
            let mut received = String::new();
            while !received.contains(text) {
                received.push_str(
                    &output
                        .recv_timeout(Duration::from_secs(3).saturating_sub(start.elapsed()))
                        .unwrap(),
                );
            }
        };
        let idle = || ptys.shell_idle("shell", &shell_processes().unwrap());
        wait_for("READY");
        assert_eq!(idle(), Some(true));
        ptys.write("shell", b"go\n").unwrap();
        wait_for("RUNNING");
        assert_eq!(idle(), Some(false));
        ptys.stop("shell").unwrap();
    }
}
