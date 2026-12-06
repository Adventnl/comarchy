use portable_pty::{ChildKiller, MasterPty, PtySize};
#[cfg(unix)]
use std::os::{fd::AsRawFd, unix::net::UnixStream};
use std::{
    io::{self, Read, Write},
    sync::{
        atomic::{AtomicBool, Ordering},
        Condvar, Mutex,
    },
    time::Duration,
};
use tauri::ipc::{Channel, InvokeResponseBody};

pub(super) const STOP_GRACE: Duration = Duration::from_millis(250);
pub(super) const STOP_TIMEOUT: Duration = Duration::from_secs(2);

pub(super) struct Session {
    pub(super) master: Mutex<Box<dyn MasterPty + Send>>,
    pub(super) writer: Mutex<Box<dyn Write + Send>>,
    pub(super) killer: Mutex<Box<dyn ChildKiller + Send + Sync>>,
    #[cfg(unix)]
    pub(super) pid: Option<u32>,
    #[cfg(target_os = "macos")]
    pub(super) executable: Option<std::path::PathBuf>,
    #[cfg(unix)]
    pub(super) foreground: std::sync::atomic::AtomicI32,
    pub(super) exited: AtomicBool,
    pub(super) stopping: AtomicBool,
    pub(super) closed: (Mutex<bool>, Condvar),
}

impl Session {
    pub(super) fn begin_stop(&self) {
        if !self.stopping.swap(true, Ordering::AcqRel) {
            self.terminate();
        }
    }

    pub(super) fn wait_closed(&self, timeout: Duration) -> bool {
        let (closed, ready) = &self.closed;
        let (closed, _) = ready
            .wait_timeout_while(closed.lock().unwrap(), timeout, |closed| !*closed)
            .unwrap();
        *closed
    }

    fn terminate(&self) {
        if self.exited.load(Ordering::Acquire) {
            return;
        }
        #[cfg(unix)]
        {
            let foreground = self.master.lock().unwrap().process_group_leader();
            if let Some(group) =
                foreground.filter(|group| *group > 1 && Some(*group) != self.leader())
            {
                self.foreground.store(group, Ordering::Release);
                self.signal_foreground(libc::SIGHUP);
            }
            if self.signal_process_group(libc::SIGHUP) {
                return;
            }
        }
        let _ = self.killer.lock().unwrap().kill();
    }

    pub(super) fn force_terminate(&self) {
        #[cfg(unix)]
        self.signal_foreground(libc::SIGKILL);
        if self.exited.load(Ordering::Acquire) {
            return;
        }
        #[cfg(unix)]
        if self.signal_process_group(libc::SIGKILL) {
            return;
        }
        let _ = self.killer.lock().unwrap().kill();
    }

    #[cfg(unix)]
    fn leader(&self) -> Option<libc::pid_t> {
        self.pid
            .and_then(|pid| libc::pid_t::try_from(pid).ok())
            .filter(|pid| *pid > 1)
    }

    #[cfg(unix)]
    pub(super) fn signal_foreground(&self, signal: libc::c_int) {
        let group = self.foreground.load(Ordering::Acquire);
        if let Some(leader) = self.leader().filter(|_| group > 1) {
            unsafe {
                if libc::getsid(group) == leader {
                    libc::kill(-group, signal);
                }
            }
        }
    }

    #[cfg(unix)]
    fn signal_process_group(&self, signal: libc::c_int) -> bool {
        // portable-pty makes the child a session leader before exec.
        let Some(pid) = self.leader() else {
            return false;
        };
        unsafe { libc::getpgid(pid) == pid && libc::kill(-pid, signal) == 0 }
    }
}

pub(super) fn pty_size(rows: u16, cols: u16) -> PtySize {
    PtySize {
        rows: rows.clamp(2, 500),
        cols: cols.clamp(2, 500),
        pixel_height: 0,
        pixel_width: 0,
    }
}

impl Session {
    pub(super) fn stream_output(
        &self,
        mut reader: Box<dyn Read + Send>,
        channel: Channel<InvokeResponseBody>,
        #[cfg(unix)] exit_notice: UnixStream,
    ) {
        #[cfg(unix)]
        let descriptor = self.master.lock().unwrap().as_raw_fd();
        let mut buffer = [0u8; 32 * 1024];
        let mut closing_bytes = 0;
        loop {
            let exited = self.exited.load(Ordering::Acquire);
            if exited && closing_bytes >= 1024 * 1024 {
                break;
            }
            #[cfg(unix)]
            if let Some(fd) = descriptor {
                match poll_output(fd, exit_notice.as_raw_fd(), exited) {
                    Ok(true) => {}
                    Ok(false) if exited => break,
                    Ok(false) => continue,
                    Err(error) if error.kind() == io::ErrorKind::Interrupted => continue,
                    Err(_) => break,
                }
            }
            match reader.read(&mut buffer) {
                Ok(0) => break,
                Ok(count) => {
                    if exited {
                        closing_bytes += count;
                    }
                    if channel
                        .send(InvokeResponseBody::Raw(buffer[..count].to_vec()))
                        .is_err()
                    {
                        break;
                    }
                }
                Err(error) if error.kind() == io::ErrorKind::Interrupted => continue,
                Err(_) => break,
            }
        }
    }
}

#[cfg(unix)]
fn poll_output(
    pty: std::os::fd::RawFd,
    exit: std::os::fd::RawFd,
    exited: bool,
) -> io::Result<bool> {
    let mut sources = [
        libc::pollfd {
            fd: pty,
            events: libc::POLLIN,
            revents: 0,
        },
        libc::pollfd {
            fd: exit,
            events: libc::POLLIN,
            revents: 0,
        },
    ];
    let (count, timeout) = if exited { (1, 0) } else { (2, -1) };

    // Both descriptors stay open here. The waiter closes the peer after marking the child exited.
    if unsafe { libc::poll(sources.as_mut_ptr(), count, timeout) } < 0 {
        return Err(io::Error::last_os_error());
    }
    Ok(sources[0].revents != 0)
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;

    #[test]
    fn exit_notice_wakes_an_idle_reader_and_preserves_pending_output() {
        use std::{sync::mpsc, thread};

        let (terminal, _program) = UnixStream::pair().unwrap();
        let (exit_notice, waiter) = UnixStream::pair().unwrap();
        let (done, result) = mpsc::channel();
        let reader = thread::spawn(move || {
            let ready = poll_output(terminal.as_raw_fd(), exit_notice.as_raw_fd(), false);
            done.send(ready.unwrap()).unwrap();
            let has_output = poll_output(terminal.as_raw_fd(), exit_notice.as_raw_fd(), true);
            done.send(has_output.unwrap()).unwrap();
        });
        drop(waiter);
        assert!(!result.recv_timeout(Duration::from_secs(2)).unwrap());
        assert!(!result.recv_timeout(Duration::from_secs(2)).unwrap());
        reader.join().unwrap();

        let (terminal, mut program) = UnixStream::pair().unwrap();
        let (exit_notice, waiter) = UnixStream::pair().unwrap();
        program.write_all(b"pending output").unwrap();
        drop(waiter);
        assert!(poll_output(terminal.as_raw_fd(), exit_notice.as_raw_fd(), true).unwrap());
    }
}
