use super::*;
use crate::{features::tests::Ready, NeoGame_AttachV1};
use neo_game_enhancement::{SessionState, PROTOCOL_VERSION};
use std::{
    fs::OpenOptions,
    io::{BufRead, BufReader, Write},
    sync::Arc,
};

fn params(suffix: &str) -> AttachV1 {
    let pid = std::process::id();
    let mut args = AttachV1 {
        size: std::mem::size_of::<AttachV1>() as u32,
        version: PROTOCOL_VERSION,
        reserved: 0,
        host_pid: pid,
        timeout_ms: 3000,
        // SAFETY: borrowed pseudo-handle to this test process.
        host_created: creation_time(unsafe { GetCurrentProcess() }).unwrap(),
        pipe_name: [0; 192],
    };
    let name = wide(&format!(
        r"\\.\pipe\lcta-neo-game-enhancement-{pid}-{suffix}"
    ));
    args.pipe_name[..name.len()].copy_from_slice(&name);
    args
}

#[test]
fn ffi_validates_host_version_name_and_releases_event_on_failure() {
    let mut args = params("attach");
    assert_eq!(args.size, 408);
    // SAFETY: null is explicitly rejected. All other pointers reference a
    // complete, readable AttachV1 record throughout the call.
    unsafe {
        assert_eq!(
            NeoGame_AttachV1(ptr::null()),
            Status::InvalidArgument as u32
        );
        for _ in 0..2 {
            assert_eq!(NeoGame_AttachV1(&args), Status::RuntimeUnavailable as u32);
        }
        args.host_created += 1;
        assert_eq!(NeoGame_AttachV1(&args), Status::InvalidHost as u32);
        args.pipe_name[4] = 0;
        assert_eq!(NeoGame_AttachV1(&args), Status::InvalidArgument as u32);
        args.version += 1;
        assert_eq!(NeoGame_AttachV1(&args), Status::VersionMismatch as u32);
    }
}

#[test]
fn real_local_pipe_and_independent_event() {
    let args = params("transport");
    let name = args.validate().unwrap();
    let server = Server::new(&args, &name).unwrap();
    let pipe = server.create_pipe(&name).unwrap();
    let event_name = wide(&format!(
        r"Local\lcta-neo-game-enhancement-{}-transport-stop",
        args.host_pid
    ));
    // SAFETY: named event created above, OpenEventW yields a new owned handle.
    let event = unsafe {
        let handle = OpenEventW(EVENT_MODIFY_STATE, 0, event_name.as_ptr());
        assert!(!handle.is_null());
        OwnedHandle::from_raw_handle(handle)
    };
    let (tx, rx) = mpsc::channel();
    let worker = thread::spawn(move || {
        let features = Features::initialize(Arc::new(Ready), Duration::from_secs(1)).unwrap();
        let mut session = Session::new(features).unwrap();
        tx.send(server.serve(&pipe, &mut session)).unwrap();
        assert_eq!(session.state, SessionState::Stopped);
    });
    let mut client = OpenOptions::new()
        .read(true)
        .write(true)
        .open(&name)
        .unwrap();
    let hello = Message::Hello.to_line().unwrap();
    client.write_all(&hello.as_bytes()[..4]).unwrap();
    client.write_all(&hello.as_bytes()[4..]).unwrap();
    let mut reader = BufReader::new(client);
    let mut reply = String::new();
    reader.read_line(&mut reply).unwrap();
    assert_eq!(
        Message::from_line(&reply).unwrap(),
        Message::Welcome {
            state: SessionState::Running
        }
    );
    reader
        .get_mut()
        .write_all(Message::Subscribe.to_line().unwrap().as_bytes())
        .unwrap();
    reply.clear();
    reader.read_line(&mut reply).unwrap();
    assert!(matches!(
        Message::from_line(&reply),
        Ok(Message::Snapshot(_))
    ));
    // No more reads. Requests expand into larger snapshots, filling the output buffer.
    let batch = Message::Subscribe.to_line().unwrap().repeat(800);
    assert!(batch.len() < MAX_LINE);
    reader.get_mut().write_all(batch.as_bytes()).unwrap();
    thread::sleep(Duration::from_millis(60));
    // SAFETY: the client owns this valid event handle.
    assert_ne!(unsafe { SetEvent(event.as_raw_handle()) }, 0);
    assert_eq!(
        rx.recv_timeout(Duration::from_secs(1)).unwrap(),
        Status::Stopped
    );
    worker.join().unwrap();
}
