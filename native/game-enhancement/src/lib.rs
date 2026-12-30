mod bindings;
mod events;
#[cfg(windows)]
mod features;
mod hooks;
mod members;
mod real;
mod runtime;
mod state;
#[cfg(windows)]
mod win;
use neo_game_enhancement::attach::{AttachRequestV1, ATTACH_ERR_INTERNAL};
use neo_game_enhancement::*;
use runtime::Runtime;
use std::sync::Mutex;

struct Core {
    instance: u32,
    revision: u32,
    runtime: Runtime,
    stopped: bool,
}
static CORE: Mutex<Option<Core>> = Mutex::new(None);

/// Real host entry called by the loader in the target game process after
/// `LoadLibraryW`. Returns 0 on acceptance; non-zero values are `ATTACH_ERR_*`.
#[no_mangle]
pub extern "C" fn NeoGame_AttachV1(request: *const AttachRequestV1) -> u32 {
    std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| real::attach_entry(request)))
        .unwrap_or(ATTACH_ERR_INTERNAL)
}

#[no_mangle]
pub extern "C" fn NeoGame_StartV1(start: Start) -> Option<Dispatch> {
    std::panic::catch_unwind(|| {
        if start.size as usize != std::mem::size_of::<Start>()
            || start.abi != ABI
            || start.instance == 0
        {
            return None;
        }
        let mut slot = CORE.lock().ok()?;
        if let Some(c) = slot.as_ref() {
            return (c.instance == start.instance && !c.stopped).then_some(dispatch as Dispatch);
        }
        let runtime = Runtime::start().ok()?;
        *slot = Some(Core {
            instance: start.instance,
            revision: 0,
            runtime,
            stopped: false,
        });
        Some(dispatch as Dispatch)
    })
    .ok()
    .flatten()
}
extern "C" fn dispatch(input: Input) -> Output {
    std::panic::catch_unwind(|| {
        let mut slot = CORE.lock().ok()?;
        let c = slot.as_mut()?;
        if input.instance != c.instance {
            return None;
        }
        if input.op == STOP {
            c.stopped = true;
            if !c.runtime.stop() {
                return None;
            }
        } else {
            if c.stopped || input.revision != c.revision {
                return None;
            }
            match input.op {
                TICK => {
                    if !c.runtime.tick() {
                        return None;
                    }
                }
                APPLY | PAUSE => {
                    let next = c.revision.checked_add(1)?;
                    let options = if input.op == PAUSE {
                        Options::default()
                    } else {
                        input.options()?
                    };
                    if !c.runtime.configure(options) {
                        return None;
                    }
                    c.revision = next;
                }
                _ => return None,
            }
        }
        Some(Output {
            ok: 1,
            events: c.runtime.events(),
            state: Input::new(c.instance, input.op, c.revision, c.runtime.options.clone()),
        })
    })
    .ok()
    .flatten()
    .unwrap_or_default()
}

#[test]
fn entry_identity_revisions_and_stop() {
    let start = Start {
        size: std::mem::size_of::<Start>() as u32,
        abi: ABI,
        instance: 11,
    };
    assert!(NeoGame_StartV1(Start { abi: 0, ..start }).is_none());
    let call = NeoGame_StartV1(start).unwrap();
    assert!(NeoGame_StartV1(start).is_some());
    assert!(NeoGame_StartV1(Start {
        instance: 22,
        ..start
    })
    .is_none());
    let mut req = Input::new(11, APPLY, 0, Options::default());
    req.shake = 101;
    assert_eq!(call(req).ok, 0);
    req.shake = 0;
    assert_eq!(call(req).state.revision, 1);
    assert_eq!(call(req).ok, 0);
    req.op = STOP;
    assert_eq!(call(req).state.options(), Some(Options::default()));
    assert_eq!(call(req).ok, 1);
    assert!(NeoGame_StartV1(start).is_none());
    assert_eq!(call(Input::new(11, APPLY, 1, Options::default())).ok, 0);
}
