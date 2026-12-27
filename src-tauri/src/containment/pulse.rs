//! A filter between a contained Linux game and the sound server.
//!
//! PulseAudio and PipeWire do anything a client asks, including recording the microphone and
//! loading a library from any path into the sound server itself, which would be a way out of the
//! sandbox. So the game talks to this filter, which passes on playback and refuses the rest.
//!
//! Wire format: a 20-byte header (length, channel, offset as two words, flags), then the payload.
//! Channel 0xFFFFFFFF carries commands, each starting with two tagged numbers: command and tag.
//! Source: `pstream.c` and `native-common.h` in PulseAudio.

use std::io::{self, Read, Write};
use std::os::unix::net::{UnixListener, UnixStream};
use std::path::PathBuf;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};

const HEADER: usize = 20;
const COMMANDS: u32 = u32::MAX;
/// The server's own limit for one frame.
const MAX_FRAME: usize = 16 * 1024 * 1024;
const MAX_COMMAND: usize = 64 * 1024;
const MAX_CONNECTIONS: usize = 16;

const ERROR: u32 = 0;
const AUTH: u32 = 8;
const ACCESS_DENIED: u32 = 1;
/// What playing sound takes, and nothing that records, loads modules, or touches other programs.
const ALLOWED: &[u32] = &[
    3, 4, // create and delete a playback stream
    AUTH, 9, // introduce itself
    10, 12, 13, 14, // look up an output, drain, statistics, latency
    20, 21, 22, 23, 24, // describe the server, its outputs and inputs
    35, // be told about changes
    41, 42, 43, 46, 60, // pause, flush, trigger, name and prebuffer a stream
    72, 74, // buffer size and sample rate
    81, 82, 84, 85, // its own description
];

struct Frame {
    header: [u8; HEADER],
    payload: Vec<u8>,
}

impl Frame {
    fn read(from: &mut impl Read) -> io::Result<Self> {
        let mut header = [0; HEADER];
        from.read_exact(&mut header)?;
        let mut frame = Frame { header, payload: Vec::new() };
        let length = frame.word(0) as usize;
        let limit = if frame.is_command() { MAX_COMMAND } else { MAX_FRAME };
        if length > limit {
            return Err(io::ErrorKind::InvalidData.into());
        }
        frame.payload = vec![0; length];
        from.read_exact(&mut frame.payload)?;
        Ok(frame)
    }

    fn write(&self, to: &mut impl Write) -> io::Result<()> {
        to.write_all(&self.header)?;
        to.write_all(&self.payload)
    }

    fn word(&self, index: usize) -> u32 {
        let at = index * 4;
        u32::from_be_bytes(self.header[at..at + 4].try_into().expect("four bytes"))
    }

    fn is_command(&self) -> bool {
        self.word(1) == COMMANDS
    }

    /// The tagged number at `index` in a command.
    fn number(&self, index: usize) -> Option<u32> {
        let at = index * 5;
        let bytes = self.payload.get(at..at + 5)?;
        (bytes[0] == b'L').then(|| u32::from_be_bytes(bytes[1..].try_into().expect("four bytes")))
    }

    fn refusal(tag: u32) -> Self {
        let mut payload = Vec::new();
        for number in [ERROR, tag, ACCESS_DENIED] {
            payload.push(b'L');
            payload.extend(number.to_be_bytes());
        }
        let mut header = [0; HEADER];
        header[..4].copy_from_slice(&(payload.len() as u32).to_be_bytes());
        header[4..8].copy_from_slice(&COMMANDS.to_be_bytes());
        Frame { header, payload }
    }
}

enum Verdict {
    Pass,
    Refuse(u32),
}

/// Decide about one frame from the game. An error ends the connection.
fn judge(frame: &mut Frame) -> io::Result<Verdict> {
    let malformed = || io::Error::from(io::ErrorKind::InvalidData);
    if !frame.is_command() {
        // The top byte marks shared memory, which AUTH below never lets the two agree on.
        return if frame.word(4) & 0xFF00_0000 == 0 { Ok(Verdict::Pass) } else { Err(malformed()) };
    }
    if frame.word(4) != 0 {
        return Err(malformed());
    }
    let (Some(command), Some(tag)) = (frame.number(0), frame.number(1)) else {
        return Err(malformed());
    };
    if !ALLOWED.contains(&command) {
        return Ok(Verdict::Refuse(tag));
    }
    if command == AUTH {
        // The version's upper half offers shared memory.
        frame.number(2).ok_or_else(malformed)?;
        frame.payload[11..13].fill(0);
    }
    Ok(Verdict::Pass)
}

/// Send the game's introduction with this process's credentials, as the server expects.
#[cfg(target_os = "linux")]
fn introduce(frame: &Frame, server: &mut UnixStream) -> io::Result<()> {
    use std::os::fd::AsRawFd;
    let mut bytes = [&frame.header[..], &frame.payload].concat();
    let me = unsafe { libc::ucred { pid: libc::getpid(), uid: libc::getuid(), gid: libc::getgid() } };
    let size = size_of::<libc::ucred>() as u32;
    // Longs, because the header in it has to be aligned.
    let mut space = [0 as libc::c_long; 8];
    let mut part = libc::iovec { iov_base: bytes.as_mut_ptr().cast(), iov_len: bytes.len() };
    // SAFETY: every pointer is to a local that outlives the call, and `space` holds one message.
    let sent = unsafe {
        let mut message: libc::msghdr = std::mem::zeroed();
        (message.msg_iov, message.msg_iovlen) = (&raw mut part, 1);
        message.msg_control = space.as_mut_ptr().cast();
        message.msg_controllen = libc::CMSG_SPACE(size) as _;
        let proof = libc::CMSG_FIRSTHDR(&raw const message);
        (*proof).cmsg_level = libc::SOL_SOCKET;
        (*proof).cmsg_type = libc::SCM_CREDENTIALS;
        (*proof).cmsg_len = libc::CMSG_LEN(size) as _;
        libc::CMSG_DATA(proof).cast::<libc::ucred>().write_unaligned(me);
        libc::sendmsg(server.as_raw_fd(), &raw const message, libc::MSG_NOSIGNAL)
    };
    let sent = usize::try_from(sent).map_err(|_| io::Error::last_os_error())?;
    server.write_all(&bytes[sent..])
}

fn from_game(mut game: UnixStream, answers: &Mutex<UnixStream>, mut server: UnixStream) -> io::Result<()> {
    loop {
        let mut frame = Frame::read(&mut game)?;
        match judge(&mut frame)? {
            #[cfg(target_os = "linux")]
            Verdict::Pass if frame.is_command() && frame.number(0) == Some(AUTH) => introduce(&frame, &mut server)?,
            Verdict::Pass => frame.write(&mut server)?,
            Verdict::Refuse(tag) => {
                Frame::refusal(tag).write(&mut *answers.lock().map_err(|_| io::ErrorKind::Other)?)?
            }
        }
    }
}

fn from_server(mut server: UnixStream, answers: &Mutex<UnixStream>) -> io::Result<()> {
    loop {
        let frame = Frame::read(&mut server)?;
        frame.write(&mut *answers.lock().map_err(|_| io::ErrorKind::Other)?)?;
    }
}

fn connect(game: UnixStream, server: &PathBuf) -> io::Result<()> {
    let server = UnixStream::connect(server)?;
    let answers = Arc::new(Mutex::new(game.try_clone()?));
    let (server_in, answers_in) = (server.try_clone()?, answers.clone());
    let back = std::thread::spawn(move || {
        let _ = from_server(server_in.try_clone()?, &answers_in);
        server_in.shutdown(std::net::Shutdown::Both)
    });
    let _ = from_game(game.try_clone()?, &answers, server.try_clone()?);
    let _ = server.shutdown(std::net::Shutdown::Both);
    let _ = game.shutdown(std::net::Shutdown::Both);
    let _ = back.join();
    Ok(())
}

/// Answer the game on `listener` until this process ends.
pub(super) fn serve(listener: UnixListener, server: PathBuf) {
    let open = Arc::new(AtomicUsize::new(0));
    std::thread::spawn(move || {
        for game in listener.incoming().flatten() {
            if open.load(Ordering::SeqCst) >= MAX_CONNECTIONS {
                continue;
            }
            open.fetch_add(1, Ordering::SeqCst);
            let (open, server) = (open.clone(), server.clone());
            std::thread::spawn(move || {
                let _ = connect(game, &server);
                open.fetch_sub(1, Ordering::SeqCst);
            });
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

    fn command(numbers: &[u32]) -> Frame {
        let mut frame = Frame::refusal(0);
        frame.payload = numbers.iter().flat_map(|n| [&b"L"[..], &n.to_be_bytes()].concat()).collect();
        frame.header[..4].copy_from_slice(&(frame.payload.len() as u32).to_be_bytes());
        frame
    }

    /// The game's end of a filtered connection, and the server's end.
    fn connected() -> (UnixStream, UnixStream, tempfile::TempDir) {
        let dir = tempfile::tempdir().unwrap();
        let (filter, real) = (dir.path().join("filter"), dir.path().join("server"));
        let server = UnixListener::bind(&real).unwrap();
        serve(UnixListener::bind(&filter).unwrap(), real);
        let game = UnixStream::connect(&filter).unwrap();
        let (server, _) = server.accept().unwrap();
        for end in [&game, &server] {
            end.set_read_timeout(Some(Duration::from_millis(500))).unwrap();
        }
        (game, server, dir)
    }

    #[test]
    fn playback_passes_in_both_directions() {
        let (mut game, mut server, _dir) = connected();
        command(&[3, 7, 1]).write(&mut game).unwrap();
        assert_eq!(Frame::read(&mut server).unwrap().payload, command(&[3, 7, 1]).payload);
        command(&[2, 7]).write(&mut server).unwrap();
        assert_eq!(Frame::read(&mut game).unwrap().number(0), Some(2));

        let mut sound = command(&[]);
        sound.header[4..8].copy_from_slice(&0u32.to_be_bytes());
        sound.header[..4].copy_from_slice(&5u32.to_be_bytes());
        sound.payload = b"sound".to_vec();
        sound.write(&mut game).unwrap();
        assert_eq!(Frame::read(&mut server).unwrap().payload, b"sound");
    }

    /// The sound server lets in only its own user, and asks for proof just after it accepts a
    /// connection. The proof has to travel with the message, or it depends on who is faster.
    #[test]
    #[cfg(target_os = "linux")]
    fn the_introduction_carries_proof_of_the_user() {
        use std::os::fd::AsRawFd;
        let (mut game, server, _dir) = connected();
        command(&[AUTH, 0, 35]).write(&mut game).unwrap();
        std::thread::sleep(Duration::from_millis(100));
        let on: libc::c_int = 1;
        let mut data = [0u8; 256];
        let mut space = [0u64; 16];
        let sender = unsafe {
            let size = size_of_val(&on) as u32;
            libc::setsockopt(server.as_raw_fd(), libc::SOL_SOCKET, libc::SO_PASSCRED, (&raw const on).cast(), size);
            let mut part = libc::iovec { iov_base: data.as_mut_ptr().cast(), iov_len: data.len() };
            let mut message: libc::msghdr = std::mem::zeroed();
            (message.msg_iov, message.msg_iovlen) = (&raw mut part, 1);
            (message.msg_control, message.msg_controllen) = (space.as_mut_ptr().cast(), size_of_val(&space) as _);
            assert!(libc::recvmsg(server.as_raw_fd(), &raw mut message, 0) > 0);
            let first = libc::CMSG_FIRSTHDR(&raw const message);
            assert!(!first.is_null());
            libc::CMSG_DATA(first).cast::<libc::ucred>().read_unaligned()
        };
        assert_eq!((sender.uid, sender.pid), (unsafe { libc::getuid() }, std::process::id() as i32));
    }

    #[test]
    fn recording_and_loading_modules_never_reach_the_server() {
        // Record, upload a sample, end the server, change others' streams, load a module, cards.
        for refused in [5, 7, 15, 37, 48, 49, 51, 52, 67, 87, 90, 103, 104, 9999] {
            let (mut game, mut server, _dir) = connected();
            command(&[refused, 42]).write(&mut game).unwrap();
            let answer = Frame::read(&mut game).unwrap();
            assert_eq!([answer.number(0), answer.number(1), answer.number(2)], [Some(ERROR), Some(42), Some(1)]);
            assert!(Frame::read(&mut server).is_err(), "command {refused} got through");
        }
    }

    #[test]
    fn shared_memory_is_never_agreed_on() {
        let (mut game, mut server, _dir) = connected();
        command(&[AUTH, 0, 0xC000_0023]).write(&mut game).unwrap();
        assert_eq!(Frame::read(&mut server).unwrap().number(2), Some(0x23));

        let mut shared = command(&[]);
        shared.header[4..8].copy_from_slice(&0u32.to_be_bytes());
        shared.header[16..20].copy_from_slice(&0x8000_0000u32.to_be_bytes());
        shared.write(&mut game).unwrap();
        assert!(Frame::read(&mut server).is_err());
    }

    #[test]
    fn an_oversized_frame_ends_the_connection() {
        let (mut game, mut server, _dir) = connected();
        let mut huge = command(&[3, 7]);
        huge.header[..4].copy_from_slice(&u32::MAX.to_be_bytes());
        // The filter may hang up after the header, before the rest is written.
        let _ = huge.write(&mut game);
        assert_eq!(Frame::read(&mut server).err().map(|e| e.kind()), Some(io::ErrorKind::UnexpectedEof));
    }
}
