use super::device::{output, spawn_logged, stop_child, Device};
use serde::Deserialize;
use std::{
    fs::File,
    io::{BufRead, BufReader, Read, Seek, SeekFrom, Write},
    net::{Shutdown, TcpStream},
    num::NonZeroU32,
    path::Path,
    process::Child,
    sync::{
        atomic::{AtomicBool, Ordering},
        Arc, Mutex,
    },
    thread::{self, JoinHandle},
    time::{Duration, Instant},
};
use tauri::ipc::{Channel, InvokeResponseBody};

const VERSION: &str = "3.3.4";
const CONFIG: u64 = 1 << 63;
const KEY: u64 = 1 << 62;
const MAX_PACKET: usize = 2 * 1024 * 1024;
const MAX_IN_FLIGHT: u32 = 24;

pub(super) struct Video {
    pub(super) display: NonZeroU32,
    server: Child,
    control: TcpStream,
    reader: Option<JoinHandle<()>>,
    interrupt: TcpStream,
    pub(super) closed: Arc<AtomicBool>,
}

pub(super) struct Subscriber {
    pub(super) id: String,
    pub(super) channel: Channel<InvokeResponseBody>,
    pub(super) sent: u32,
    pub(super) ack: u32,
    pub(super) need_key: bool,
}

impl Video {
    pub(super) fn open(
        device: &Device,
        jar: &Path,
        log: &Path,
        feed: Arc<Mutex<Option<Subscriber>>>,
        stop: &AtomicBool,
    ) -> Result<Self, String> {
        let id = uuid::Uuid::new_v4().simple().to_string();
        let id = &id[1..8]; // scrcpy accepts a positive 31-bit instance ID.
        let socket = format!("scrcpy_{id:0>8}");
        let remote = format!("/data/local/tmp/comarchy-{id}.jar");
        let mut server_log = File::open(log).map_err(|error| error.to_string())?;
        server_log
            .seek(SeekFrom::End(0))
            .map_err(|error| error.to_string())?;
        output(device.adb().arg("push").arg(jar).arg(&remote))?;
        let server = spawn_logged(
            device.adb().args([
                "shell",
                &format!("CLASSPATH={remote}"),
                "app_process",
                "/",
                "com.genymobile.scrcpy.Server",
                VERSION,
                &format!("scid={id}"),
                "tunnel_forward=true",
                "send_dummy_byte=false",
                "send_device_meta=false",
                "audio=false",
                "clipboard_autosync=false",
                "new_display=",
                "vd_system_decorations=false",
                "display_ime_policy=local",
                "max_size=1920",
                "max_fps=60",
                "video_bit_rate=8000000",
                "video_codec_options=i-frame-interval=1",
            ]),
            log,
        );
        let mut server = match server {
            Ok(server) => server,
            Err(error) => {
                let _ = output(device.adb().args(["shell", "rm", "-f", &remote]));
                return Err(error);
            }
        };
        let deadline = Instant::now() + Duration::from_secs(10);
        let video = loop {
            match device.socket(&socket) {
                Ok(socket) => break Ok(socket),
                Err(_)
                    if !stop.load(Ordering::Acquire)
                        && Instant::now() < deadline
                        && matches!(server.try_wait(), Ok(None)) =>
                {
                    thread::sleep(Duration::from_millis(100))
                }
                Err(_) => {
                    break Err("Could not start the Android display. See Build output.".to_owned())
                }
            }
        };
        let streams = video.and_then(|video| {
            let control = device
                .socket(&socket)
                .map_err(|err| format!("Could not connect Android controls. {err}"))?;
            let display = wait_for_display(server_log, &mut server, stop, deadline)?;
            let interrupt = video.try_clone().map_err(|err| err.to_string())?;
            Ok((video, control, display, interrupt))
        });
        let (video, control, display, interrupt) = match streams {
            Ok(streams) => streams,
            Err(error) => {
                let _ = stop_child(&mut server);
                let _ = output(device.adb().args(["shell", "rm", "-f", &remote]));
                return Err(error);
            }
        };
        let closed = Arc::new(AtomicBool::new(false));
        let done = closed.clone();
        let reader = thread::spawn(move || {
            let _ = read_video(video, feed);
            done.store(true, Ordering::Release);
        });
        Ok(Self {
            display,
            server,
            control,
            reader: Some(reader),
            closed,
            interrupt,
        })
    }

    pub(super) fn control(&mut self, bytes: &[u8]) -> Result<(), String> {
        self.control
            .write_all(bytes)
            .map_err(|error| format!("Android controls disconnected. {error}"))
    }

    pub(super) fn reset(&mut self) -> Result<(), String> {
        self.control(&[17])
    }
}

fn wait_for_display(
    log: File,
    server: &mut Child,
    stop: &AtomicBool,
    deadline: Instant,
) -> Result<NonZeroU32, String> {
    let mut log = BufReader::new(log);
    let mut line = Vec::new();
    while !stop.load(Ordering::Acquire) && Instant::now() < deadline {
        if log
            .read_until(b'\n', &mut line)
            .map_err(|error| error.to_string())?
            == 0
        {
            if server
                .try_wait()
                .map_err(|error| error.to_string())?
                .is_some()
            {
                break;
            }
            thread::sleep(Duration::from_millis(50));
        } else if line.ends_with(b"\n") {
            if let Some(display) = display_id(&String::from_utf8_lossy(&line)) {
                return Ok(display);
            }
            line.clear();
        }
    }
    Err("Could not create an app display. See Build output and check the virtual device's Android version.".into())
}

fn display_id(line: &str) -> Option<NonZeroU32> {
    // The pinned server reports the ID assigned to its virtual display on stdout.
    line.trim_end()
        .strip_prefix("[server] INFO: New display: ")?
        .rsplit_once(" (id=")?
        .1
        .strip_suffix(')')?
        .parse()
        .ok()
}

impl Drop for Video {
    fn drop(&mut self) {
        let _ = self.control.shutdown(Shutdown::Both);
        let _ = self.interrupt.shutdown(Shutdown::Both);
        let _ = stop_child(&mut self.server);
        if let Some(reader) = self.reader.take() {
            let _ = reader.join();
        }
    }
}

fn read_video(mut socket: TcpStream, feed: Arc<Mutex<Option<Subscriber>>>) -> std::io::Result<()> {
    let mut header = [0_u8; 12];
    socket.read_exact(&mut header)?;
    if &header[..4] != b"h264" {
        return Err(std::io::Error::other("Android did not provide H.264 video"));
    }
    socket.set_read_timeout(None)?;
    let mut config = Vec::new();
    loop {
        socket.read_exact(&mut header)?;
        let flags = u64::from_be_bytes(header[..8].try_into().unwrap());
        let size = u32::from_be_bytes(header[8..].try_into().unwrap()) as usize;
        if size == 0 || size > MAX_PACKET {
            return Err(std::io::Error::other("Invalid Android video packet length"));
        }
        let is_config = flags & CONFIG != 0;
        let is_key = flags & KEY != 0;
        let mut packet = vec![0; 13 + size];
        socket.read_exact(&mut packet[13..])?;
        let mut current = feed.lock().unwrap();
        if is_config {
            config = packet[13..].to_vec();
            if let Some(subscriber) = current.as_mut() {
                subscriber.need_key = true;
            }
            continue;
        }
        let Some(subscriber) = current.as_mut() else {
            continue;
        };
        if subscriber.sent - subscriber.ack >= MAX_IN_FLIGHT {
            subscriber.need_key = true;
            continue;
        }
        if (subscriber.need_key && !is_key) || config.is_empty() {
            continue;
        }
        let sequence = subscriber.sent + 1;
        packet[..4].copy_from_slice(&sequence.to_be_bytes());
        packet[4] = u8::from(is_key);
        packet[5..13].copy_from_slice(&(flags & !(CONFIG | KEY)).to_be_bytes());
        if is_key {
            packet.splice(13..13, config.iter().copied());
        }
        if subscriber
            .channel
            .send(InvokeResponseBody::Raw(packet))
            .is_ok()
        {
            subscriber.sent = sequence;
            subscriber.need_key = false;
        } else {
            *current = None;
        }
    }
}

#[derive(Deserialize)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub(in crate::app) enum Input {
    Touch {
        action: Touch,
        x: u16,
        y: u16,
        width: u16,
        height: u16,
    },
    Key {
        key: Key,
    },
    Text {
        text: String,
    },
    Rotate,
    Reload,
}

#[derive(Clone, Copy, Deserialize)]
#[serde(rename_all = "lowercase")]
pub(in crate::app) enum Touch {
    Down,
    Up,
    Move,
    Cancel,
}

#[derive(Clone, Copy, Deserialize)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub(in crate::app) enum Key {
    Back = 4,
    Enter = 66,
    Del = 67,
    ForwardDel = 112,
    Tab = 61,
    DpadUp = 19,
    DpadDown = 20,
    DpadLeft = 21,
    DpadRight = 22,
    MoveHome = 122,
    MoveEnd = 123,
    PageUp = 92,
    PageDown = 93,
    Space = 62,
}

impl Input {
    pub(super) fn encode(self) -> Result<Vec<u8>, String> {
        match self {
            Self::Touch {
                action,
                x,
                y,
                width,
                height,
            } if x < width && y < height => {
                let mut bytes = vec![2, action as u8];
                bytes.extend(u64::MAX.to_be_bytes());
                bytes.extend(u32::from(x).to_be_bytes());
                bytes.extend(u32::from(y).to_be_bytes());
                bytes.extend(width.to_be_bytes());
                bytes.extend(height.to_be_bytes());
                bytes.extend(
                    (if matches!(action, Touch::Up | Touch::Cancel) {
                        0_u16
                    } else {
                        u16::MAX
                    })
                    .to_be_bytes(),
                );
                bytes.extend([0; 8]);
                Ok(bytes)
            }
            Self::Key { key } => {
                let mut bytes = Vec::with_capacity(28);
                for action in [0, 1] {
                    bytes.extend([0, action]);
                    bytes.extend((key as u32).to_be_bytes());
                    bytes.extend([0; 8]);
                }
                Ok(bytes)
            }
            Self::Text { text } if !text.is_empty() && text.len() <= 8192 => {
                // Key injection preserves ordinary typing. Clipboard paste supports Unicode and IMEs.
                if text.len() == 1 && text.as_bytes()[0].is_ascii_graphic() {
                    Ok(vec![1, 0, 0, 0, 1, text.as_bytes()[0]])
                } else {
                    let mut bytes = vec![9];
                    bytes.extend([0; 8]); // No clipboard acknowledgement.
                    bytes.push(1);
                    bytes.extend((text.len() as u32).to_be_bytes());
                    bytes.extend(text.as_bytes());
                    Ok(bytes)
                }
            }
            Self::Rotate => Ok(vec![11]),
            _ => Err("Invalid Android input.".into()),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::display_id;

    #[test]
    fn accepts_the_scrcpy_virtual_display_id_and_rejects_the_default_display() {
        let display = |id| {
            display_id(&format!(
                "[server] INFO: New display: 1080x2400/420 (id={id})\r\n"
            ))
        };
        assert_eq!(display(2).unwrap().get(), 2);
        assert_eq!(display(0), None);
        assert_eq!(
            display_id("[server] INFO: Display disconnected (id=2)"),
            None
        );
    }
}
