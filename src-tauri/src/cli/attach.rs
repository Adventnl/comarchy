use super::{socket, write_bytes, Request, PROTOCOL};
use serde_json::{json, Value};
use std::{
    io::{self, Read},
    mem::MaybeUninit,
    os::fd::AsRawFd,
};

pub(super) fn run(request: Request) -> Result<(), String> {
    let raw = RawTerminal::enter()?;
    let id = request.params["id"].clone();
    let mut result = socket::call(&request, false)?;
    let generation = result["token"].clone();
    let call = |name: &str, params: Value| {
        socket::call(
            &Request {
                version: PROTOCOL,
                command: name.into(),
                params,
            },
            false,
        )
    };
    let mut size = None;
    let mut input = io::stdin().lock();
    let mut buffer = [0; 4096];
    let mut warned = false;
    loop {
        if result["truncated"] == true && !warned {
            eprintln!("Earlier terminal output has expired.\r");
            warned = true;
        }
        write_bytes(&result)?;
        let has_data = result["bytes"]
            .as_array()
            .is_some_and(|bytes| !bytes.is_empty());
        if result["running"] != true && !has_data {
            return Ok(());
        }
        if result["running"] == true {
            let next_size = raw.size();
            if next_size != size {
                if let Some((rows, cols)) = next_size {
                    call(
                        "terminal resize",
                        json!({"id": id, "generation": generation, "rows": rows, "cols": cols}),
                    )?;
                }
                size = next_size;
            }
            if raw.input_ready(if has_data { 0 } else { 125 })? {
                let count = input.read(&mut buffer).map_err(|err| err.to_string())?;
                if count == 0 {
                    return Ok(());
                }
                let detach = buffer[..count].iter().position(|byte| *byte == 0x1d);
                let bytes = &buffer[..detach.unwrap_or(count)];
                if !bytes.is_empty() {
                    call(
                        "terminal write",
                        json!({"id": id, "generation": generation, "bytes": bytes}),
                    )?;
                }
                if detach.is_some() {
                    return Ok(());
                }
            }
        }
        result = call(
            "terminal read",
            json!({"id": id, "generation": generation, "cursor": result["next"]}),
        )?;
    }
}

struct RawTerminal {
    fd: libc::c_int,
    original: libc::termios,
}

impl RawTerminal {
    fn enter() -> Result<Self, String> {
        let fd = io::stdin().as_raw_fd();
        let mut original = MaybeUninit::uninit();
        if unsafe { libc::tcgetattr(fd, original.as_mut_ptr()) } != 0 {
            return Err(
                "Attach requires an interactive terminal. Use terminal read for scripted output."
                    .into(),
            );
        }
        let original = unsafe { original.assume_init() };
        let mut raw = original;
        unsafe { libc::cfmakeraw(&mut raw) };
        if unsafe { libc::tcsetattr(fd, libc::TCSANOW, &raw) } != 0 {
            return Err(io::Error::last_os_error().to_string());
        }
        Ok(Self { fd, original })
    }

    fn size(&self) -> Option<(u16, u16)> {
        let mut size = MaybeUninit::<libc::winsize>::uninit();
        if unsafe { libc::ioctl(self.fd, libc::TIOCGWINSZ, size.as_mut_ptr()) } != 0 {
            return None;
        }
        let size = unsafe { size.assume_init() };
        (size.ws_row > 0 && size.ws_col > 0).then_some((size.ws_row, size.ws_col))
    }

    fn input_ready(&self, timeout: libc::c_int) -> Result<bool, String> {
        let mut fd = libc::pollfd {
            fd: self.fd,
            events: libc::POLLIN,
            revents: 0,
        };
        match unsafe { libc::poll(&mut fd, 1, timeout) } {
            0 => Ok(false),
            n if n > 0 => Ok(true),
            _ => {
                let error = io::Error::last_os_error();
                if error.kind() == io::ErrorKind::Interrupted {
                    Ok(false)
                } else {
                    Err(error.to_string())
                }
            }
        }
    }
}

impl Drop for RawTerminal {
    fn drop(&mut self) {
        unsafe { libc::tcsetattr(self.fd, libc::TCSANOW, &self.original) };
    }
}
