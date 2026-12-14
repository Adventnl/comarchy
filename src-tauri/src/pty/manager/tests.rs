use super::*;
use std::{io, sync::mpsc};
use std::{path::Path, time::Duration};

const TEST_TIMEOUT: Duration = Duration::from_secs(5);

fn shell(cwd: &Path, script: &str) -> Launch {
    Launch {
        program: PathBuf::from("/bin/sh"),
        args: vec!["-c".into(), script.into()],
        cwd: cwd.to_owned(),
        env: HashMap::new(),
        rows: 24,
        cols: 80,
    }
}

fn capture() -> (Channel<InvokeResponseBody>, mpsc::Receiver<Vec<u8>>) {
    let (tx, rx) = mpsc::channel();
    let channel = Channel::new(move |body| {
        if let InvokeResponseBody::Raw(bytes) = body {
            let _ = tx.send(bytes);
        }
        Ok(())
    });
    (channel, rx)
}

fn await_text(output: &mpsc::Receiver<Vec<u8>>, expected: &str) {
    let deadline = Instant::now() + TEST_TIMEOUT;
    let mut buffered = Vec::new();
    loop {
        buffered.extend(
            output
                .recv_timeout(deadline.saturating_duration_since(Instant::now()))
                .unwrap_or_else(|error| {
                    panic!(
                        "Waiting for {expected:?}: {error}; received {:?}",
                        String::from_utf8_lossy(&buffered)
                    )
                }),
        );
        if buffered
            .windows(expected.len())
            .any(|bytes| bytes == expected.as_bytes())
        {
            return;
        }
    }
}

#[test]
fn ten_terminals_keep_input_output_and_exit_isolated() {
    let manager = PtyManager::default();
    let directory = tempfile::tempdir().unwrap();
    let root = directory.path().canonicalize().unwrap();
    let (exit, exits) = mpsc::channel();
    let mut output = Vec::new();
    let script = r#"
        stty -echo
        printf 'ready\n'
        IFS= read -r first
        IFS= read -r second
        printf 'checkout=%s size=%s [%s] [%s]\n' "$PWD" "$(stty size)" "$first" "$second"
        exit 7
    "#;
    for slot in 0..10 {
        let id = format!("pane-{slot}");
        let cwd = root.join(&id);
        std::fs::create_dir(&cwd).unwrap();
        let (channel, rx) = capture();
        let exit = exit.clone();
        manager
            .start(id.clone(), shell(&cwd, script), channel, move |status| {
                exit.send((slot, status.exit_code())).unwrap();
            })
            .unwrap();
        output.push((id, cwd, rx));
    }

    for (slot, (id, _, rx)) in output.iter().enumerate() {
        await_text(rx, "ready");
        manager
            .resize(id, 30 + slot as u16, 75 + slot as u16)
            .unwrap();
        manager
            .write(id, format!("中文-{slot}\r🌱-{slot}\r").as_bytes())
            .unwrap();
    }
    for (slot, (_, cwd, rx)) in output.iter().enumerate() {
        await_text(
            rx,
            &format!(
                "checkout={} size={} {} [中文-{slot}] [🌱-{slot}]",
                cwd.display(),
                30 + slot,
                75 + slot,
            ),
        );
    }
    let mut received = (0..10)
        .map(|_| exits.recv_timeout(TEST_TIMEOUT).unwrap())
        .collect::<Vec<_>>();
    received.sort_unstable();
    assert_eq!(received, (0..10).map(|slot| (slot, 7)).collect::<Vec<_>>());
    manager.shutdown();
    assert!(output.iter().all(|(id, _, _)| !manager.contains(id)));
}

#[test]
fn stop_waits_for_an_uncooperative_child() {
    let manager = PtyManager::default();
    let directory = tempfile::tempdir().unwrap();
    let (channel, output) = capture();
    let (exit, exits) = mpsc::channel();
    let script = "trap '' HUP; printf 'ready\\n'; exec /bin/cat >/dev/null";
    manager
        .start(
            "terminal".into(),
            shell(directory.path(), script),
            channel,
            move |status| {
                let _ = exit.send(status);
            },
        )
        .unwrap();
    await_text(&output, "ready");
    let pid = manager.session("terminal").unwrap().pid.unwrap() as libc::pid_t;
    manager.stop("terminal").unwrap();

    assert!(!manager.contains("terminal"));
    assert!(exits.try_recv().is_err());
    assert_eq!(unsafe { libc::kill(pid, 0) }, -1);
    assert_eq!(io::Error::last_os_error().raw_os_error(), Some(libc::ESRCH));
}

#[test]
fn a_replacement_waits_for_the_prior_exit_callback() {
    let manager = PtyManager::default();
    let directory = tempfile::tempdir().unwrap();
    let (channel, _output) = capture();
    let (exiting, entered) = mpsc::channel();
    let (finish, released) = mpsc::channel();
    manager
        .start(
            "terminal".into(),
            shell(directory.path(), "exit 0"),
            channel,
            move |_| {
                exiting.send(()).unwrap();
                released.recv_timeout(TEST_TIMEOUT).unwrap();
            },
        )
        .unwrap();
    entered.recv_timeout(TEST_TIMEOUT).unwrap();

    assert!(manager.contains("terminal"));
    let (replacement, _output) = capture();
    assert_eq!(
        manager.start(
            "terminal".into(),
            shell(directory.path(), "exit 0"),
            replacement,
            |_| {}
        ),
        Err("This terminal is already running.".into()),
    );
    finish.send(()).unwrap();
    manager.stop("terminal").unwrap();
    assert!(!manager.contains("terminal"));
}

#[cfg(target_os = "macos")]
#[test]
fn foreground_command_tracks_the_interactive_shell() {
    let manager = PtyManager::default();
    let root = tempfile::tempdir().unwrap();
    let mut launch = shell(
        root.path(),
        "print READY; read line; /bin/sleep 1; print DONE; read line",
    );
    launch.program = "/bin/zsh".into();
    launch.args.insert(0, "-fi".into());
    let (channel, output) = capture();
    manager
        .start("shell".into(), launch, channel, |_| {})
        .unwrap();

    await_text(&output, "READY");
    assert!(!manager.foreground_command("shell"));
    manager.write("shell", b"go\n").unwrap();
    let deadline = Instant::now() + TEST_TIMEOUT;
    while !manager.foreground_command("shell") {
        assert!(
            Instant::now() < deadline,
            "Shell command did not take the terminal"
        );
        thread::sleep(Duration::from_millis(10));
    }

    await_text(&output, "DONE");
    assert!(!manager.foreground_command("shell"));
    manager.stop("shell").unwrap();
}
