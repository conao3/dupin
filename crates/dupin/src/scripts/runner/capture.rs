use std::collections::VecDeque;
use std::io::{self, Read};
use std::os::fd::{AsRawFd, RawFd};
use std::process::ChildStderr;

use dupin_core::script::{LineDecoder, OutputBuffer, Stream};

use super::Status;

pub(super) const SHELL_TAIL_BYTES: usize = 512;
const SHELL_TAIL_LINES: usize = 4;

#[derive(Default)]
pub(super) struct ShellOutput {
    pub(super) tail: VecDeque<u8>,
    pub(super) inherited_stderr: Option<ChildStderr>,
}

impl ShellOutput {
    pub(super) fn feed(&mut self, bytes: &[u8]) {
        let bytes = &bytes[bytes.len().saturating_sub(SHELL_TAIL_BYTES)..];
        self.tail.extend(bytes);
        self.tail.retain_back(SHELL_TAIL_BYTES);
    }

    pub(super) fn result(&mut self, status: Status) -> Result<(), String> {
        if !status.failed() {
            return Ok(());
        }
        let text = String::from_utf8_lossy(self.tail.make_contiguous());
        let text = text.trim_end();
        let tail = text
            .rmatch_indices('\n')
            .nth(SHELL_TAIL_LINES - 1)
            .map_or(text, |(index, _)| &text[index + 1..]);
        if tail.is_empty() {
            Err(status.to_string())
        } else {
            Err(format!("{status}\n{tail}"))
        }
    }
}

#[derive(Default)]
pub(super) struct BoundedOutput {
    pub(super) limit: usize,
    pub(super) stdout: Vec<u8>,
    pub(super) stderr: Vec<u8>,
    pub(super) truncated: bool,
}

impl BoundedOutput {
    pub(super) fn feed(&mut self, stream: Stream, bytes: &[u8]) {
        let kept = match stream {
            Stream::Stdout => &mut self.stdout,
            Stream::Stderr => &mut self.stderr,
        };
        let room = self.limit - kept.len();
        self.truncated |= bytes.len() > room;
        kept.extend_from_slice(&bytes[..bytes.len().min(room)]);
    }
}

pub(super) enum Capture<'a> {
    Script(&'a mut OutputBuffer),
    Shell(&'a mut ShellOutput),
    Bounded(&'a mut BoundedOutput),
}

pub(super) fn drain(mut stderr: ChildStderr) {
    if set_nonblocking(stderr.as_raw_fd(), false).is_ok() {
        let _ = io::copy(&mut stderr, &mut io::sink());
    }
}

pub(super) fn set_nonblocking(fd: RawFd, enabled: bool) -> io::Result<()> {
    let flags = unsafe { libc::fcntl(fd, libc::F_GETFL) };
    if flags == -1 {
        return Err(io::Error::last_os_error());
    }
    let flags = if enabled {
        flags | libc::O_NONBLOCK
    } else {
        flags & !libc::O_NONBLOCK
    };
    if unsafe { libc::fcntl(fd, libc::F_SETFL, flags) } == -1 {
        return Err(io::Error::last_os_error());
    }
    Ok(())
}

pub(super) struct Pipe<R> {
    pub(super) reader: Option<R>,
    pub(super) stream: Stream,
    pub(super) decoder: LineDecoder,
}

impl<R: Read + AsRawFd> Pipe<R> {
    pub(super) fn new(reader: Option<R>, stream: Stream) -> io::Result<Self> {
        if let Some(reader) = &reader {
            set_nonblocking(reader.as_raw_fd(), true)?;
        }
        Ok(Self {
            reader,
            stream,
            decoder: LineDecoder::default(),
        })
    }

    pub(super) fn fd(&self) -> RawFd {
        self.reader.as_ref().map_or(-1, AsRawFd::as_raw_fd)
    }

    pub(super) fn read(&mut self, bytes: &mut [u8], capture: &mut Capture<'_>) -> io::Result<bool> {
        let Some(reader) = &mut self.reader else {
            return Ok(false);
        };
        match reader.read(bytes) {
            Ok(0) => Ok(self.close(capture)),
            Ok(count) => {
                match capture {
                    Capture::Script(output) => self.decoder.feed(&bytes[..count], self.stream, output),
                    Capture::Shell(output) => output.feed(&bytes[..count]),
                    Capture::Bounded(output) => output.feed(self.stream, &bytes[..count]),
                }
                Ok(true)
            }
            Err(error)
                if matches!(
                    error.kind(),
                    io::ErrorKind::Interrupted | io::ErrorKind::WouldBlock
                ) =>
            {
                Ok(false)
            }
            Err(error) => {
                self.close(capture);
                Err(error)
            }
        }
    }

    pub(super) fn close(&mut self, capture: &mut Capture<'_>) -> bool {
        self.reader = None;
        if let Capture::Script(output) = capture
            && self.decoder.has_pending()
        {
            self.decoder.finish(self.stream, output);
            return true;
        }
        false
    }
}
