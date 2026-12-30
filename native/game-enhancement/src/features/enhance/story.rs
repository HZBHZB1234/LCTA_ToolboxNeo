//! M01. Both observations run on the Unity thread. No sleeping worker can
//! deliver a stale confirmation after a scene change or a cancelled prompt.
use super::*;
use crate::runtime::Class;

const STORY: i32 = 3; // SCENE_STATE.Story, D 612537
const DELAY: Duration = Duration::from_millis(320);
const THROTTLE: Duration = Duration::from_secs(2);

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Key {
    Escape,
    Enter,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Focus {
    Loading,
    Dialog(Object),
    Confirm(Object),
    Blocked,
}

#[derive(Default, Clone, Copy, PartialEq, Eq, Debug)]
enum Step {
    #[default]
    Outside,
    Waiting,
    Escaped {
        popup: Object,
        sent: Instant,
        opened: bool,
    },
    Finished,
}

#[derive(Default)]
struct Sequence {
    step: Step,
    last: Option<Instant>,
}

impl Sequence {
    fn close(&mut self, closing: Object) {
        if matches!(self.step, Step::Escaped {popup, ..} if popup == closing) {
            self.step = Step::Finished;
        }
    }

    fn scene(&mut self, scene: i32) {
        if scene != STORY {
            self.step = Step::Outside;
        } else if self.step == Step::Outside {
            self.step = Step::Waiting;
        }
    }

    fn advance(&mut self, now: Instant, focus: Focus) -> Option<Key> {
        match (self.step, focus) {
            (Step::Waiting, Focus::Loading) => {}
            (Step::Waiting, Focus::Dialog(popup)) => {
                if self.last.is_some_and(|t| now.duration_since(t) < THROTTLE) {
                    return None;
                }
                self.last = Some(now);
                self.step = Step::Escaped {
                    popup,
                    sent: now,
                    opened: false,
                };
                return Some(Key::Escape);
            }
            (
                Step::Escaped {
                    popup,
                    sent,
                    opened: false,
                },
                Focus::Dialog(expected),
            ) if popup == expected && now.duration_since(sent) < DELAY => {}
            (Step::Escaped { popup, sent, .. }, Focus::Confirm(expected)) if popup == expected => {
                let elapsed = now.duration_since(sent);
                if elapsed < DELAY {
                    self.step = Step::Escaped {
                        popup,
                        sent,
                        opened: true,
                    };
                } else {
                    self.step = Step::Finished;
                    if elapsed < THROTTLE {
                        return Some(Key::Enter);
                    }
                }
            }
            (Step::Outside | Step::Finished, _) => {}
            _ => self.step = Step::Finished,
        }
        None
    }
}

struct Input {
    global: Field,
    scene: Field,
    current: Method,
    related: Field,
    story: Class,
    popup: Field,
    ending: Field,
    blocked: Field,
    opened: Field,
    cancel: Field,
    game_object: Method,
    active: Method,
}

impl Input {
    fn focus(&self, rt: &dyn Runtime, keyboard: Object, step: Step) -> Result<Focus> {
        let data = object(invoke(rt, self.current, Receiver::Instance(keyboard), &[])?)?;
        let Some(data) = data else {
            return Ok(Focus::Loading);
        };
        let Some(owner) = object(read(rt, self.related, data)?)? else {
            return Ok(Focus::Loading);
        };
        if let Step::Escaped { popup, .. } = step {
            if owner == popup {
                if !flag(read(rt, self.opened, popup)?)? {
                    return Ok(Focus::Blocked);
                }
                // StorySkipPopup.Open hides the cancel button on an
                // unskippable story. Never confirm that notice.
                let Some(cancel) = object(read(rt, self.cancel, popup)?)? else {
                    return Ok(Focus::Blocked);
                };
                let Some(go) = object(invoke(
                    rt,
                    self.game_object,
                    Receiver::Instance(cancel),
                    &[],
                )?)?
                else {
                    return Ok(Focus::Blocked);
                };
                return Ok(
                    if flag(invoke(rt, self.active, Receiver::Instance(go), &[])?)? {
                        Focus::Confirm(popup)
                    } else {
                        Focus::Blocked
                    },
                );
            }
        }
        if !rt.is_instance(owner, self.story)?
            || flag(read(rt, self.ending, owner)?)?
            || flag(read(rt, self.blocked, owner)?)?
        {
            return Ok(Focus::Blocked);
        }
        let Some(popup) = object(read(rt, self.popup, owner)?)? else {
            return Ok(Focus::Loading);
        };
        if flag(read(rt, self.opened, popup)?)? {
            return Ok(Focus::Blocked);
        }
        Ok(Focus::Dialog(popup))
    }

    fn tick(
        &self,
        rt: &dyn Runtime,
        keyboard: Object,
        seq: &mut Sequence,
        enabled: &AtomicBool,
    ) -> Result<bool> {
        if seq.step == Step::Outside {
            return Ok(false);
        }
        let global = object(rt.read(Slot {
            field: self.global,
            on: Receiver::Static,
        })?)?;
        let Some(global) = global else {
            seq.step = Step::Outside;
            return Ok(false);
        };
        seq.scene(integer(read(rt, self.scene, global)?)?);
        if matches!(seq.step, Step::Outside | Step::Finished) {
            return Ok(false);
        }
        if !platform::foreground() {
            seq.step = Step::Finished;
            return Ok(false);
        }
        let focus = self.focus(rt, keyboard, seq.step)?;
        if let Some(key) = seq.advance(Instant::now(), focus) {
            if !enabled.load(Ordering::Acquire) {
                return Ok(false);
            }
            platform::send(key)?;
            return Ok(key == Key::Enter);
        }
        Ok(false)
    }
}

pub(super) struct Story(Arc<AtomicBool>);

impl Effect for Story {
    const ID: DisplayId = DisplayId::M01;
    type Setting = ();
    fn setting(options: &DisplayOptions) -> Option<()> {
        options.auto_skip_story.then_some(())
    }
    fn release(&self) -> Result<()> {
        self.0.store(false, Ordering::Release);
        Ok(())
    }

    fn start(ctx: &mut FeatureContext<'_>, hooks: &mut Hooks, (): ()) -> Result<Self> {
        let rt = ctx.runtime.clone();
        let global = rt.class("", "GlobalGameManager")?;
        let keyboard = rt.class("", "KeyboardInputManager")?;
        let scene = rt.field(global, "sceneState")?;
        let manager = rt.class("StorySystem", "StoryManager")?;
        let popup = rt.class("StorySystem", "StorySkipPopup")?;
        let data = rt.class("", "KeyboardInputData")?;
        let go = rt.class("UnityEngine", "GameObject")?;
        let input = Input {
            global: rt.field(global, "_instance")?,
            scene,
            current: rt.method(keyboard, "get_CurrentInputable", &[], Type::Object(data))?,
            related: rt.field(data, "<RelatedObject>k__BackingField")?,
            story: manager,
            popup: rt.field(manager, "_skipPopupUI")?,
            ending: rt.field(manager, "_isEndingScenario")?,
            blocked: rt.field(manager, "_isBlockKeyboardInput")?,
            opened: rt.field(rt.class("MainUI", "UIPopup")?, "_isOpened")?,
            cancel: rt.field(popup, "_cancleButton")?,
            game_object: rt.method(
                rt.class("UnityEngine", "Component")?,
                "get_gameObject",
                &[],
                Type::Object(go),
            )?,
            active: rt.method(go, "get_activeInHierarchy", &[], Type::Bool)?,
        };
        let loaded = rt.target(rt.method(
            global,
            "SetFrameRateOnSceneLoaded",
            &[Type::String],
            Type::Void,
        )?)?;
        let tick = rt.target(rt.method(keyboard, "Update", &[], Type::Void)?)?;
        let close = rt.target(rt.method(popup, "Close", &[], Type::Void)?)?;
        let sequence = Arc::new(Mutex::new(Sequence::default()));
        let scenes = sequence.clone();
        let closing = sequence.clone();
        let scene_rt = rt.clone();
        let enabled = Arc::new(AtomicBool::new(true));
        let active = enabled.clone();
        // SAFETY: these are observation-only instance void methods. Read this
        // during the call. Recheck scene and input ownership on each Update.
        unsafe {
            hooks.add(ctx, loaded, move |call| {
                if call.phase() == Phase::After {
                    let Ok(mut seq) = scenes.try_lock() else {
                        return Ok(false);
                    };
                    let current = read(scene_rt.as_ref(), scene, this(call)?).and_then(integer);
                    seq.scene(current.unwrap_or(-1));
                    current?;
                }
                Ok(false)
            })?;
            // UIPopup._isOpened can remain true during the close animation.
            // Cancel before it starts, even if the popup still owns input.
            hooks.add(ctx, close, move |call| {
                if call.phase() == Phase::Before {
                    if let Ok(mut seq) = closing.try_lock() {
                        seq.close(this(call)?);
                    }
                }
                Ok(false)
            })?;
            hooks.add(ctx, tick, move |call| {
                if call.phase() != Phase::After || !active.load(Ordering::Acquire) {
                    return Ok(false);
                }
                let Ok(mut seq) = sequence.try_lock() else {
                    return Ok(false);
                };
                let result = input.tick(rt.as_ref(), this(call)?, &mut seq, &active);
                if result.is_err() {
                    seq.step = Step::Finished;
                }
                result
            })?;
        }
        Ok(Self(enabled))
    }
}

#[cfg(all(windows, target_arch = "x86_64", target_env = "msvc"))]
mod platform {
    use super::*;
    use windows_sys::Win32::UI::{
        Input::KeyboardAndMouse::{
            SendInput, INPUT, INPUT_0, INPUT_KEYBOARD, KEYBDINPUT, KEYEVENTF_KEYUP, VK_ESCAPE,
            VK_RETURN,
        },
        WindowsAndMessaging::{GetForegroundWindow, GetWindowThreadProcessId},
    };

    pub(super) fn foreground() -> bool {
        let mut pid = 0;
        // SAFETY: the OS checks the HWND and writes a single u32 to pid.
        unsafe {
            GetWindowThreadProcessId(GetForegroundWindow(), &mut pid);
        }
        pid == std::process::id()
    }

    pub(super) fn send(key: Key) -> Result<()> {
        let vk = match key {
            Key::Escape => VK_ESCAPE,
            Key::Enter => VK_RETURN,
        };
        let event = |flags| INPUT {
            r#type: INPUT_KEYBOARD,
            Anonymous: INPUT_0 {
                ki: KEYBDINPUT {
                    wVk: vk,
                    dwFlags: flags,
                    ..Default::default()
                },
            },
        };
        let events = [event(0), event(KEYEVENTF_KEYUP)];
        if !foreground() {
            return Err(Error::StateConflict);
        }
        let size = std::mem::size_of::<INPUT>() as i32;
        // SAFETY: two initialized keyboard records, borrowed only for SendInput.
        match unsafe { SendInput(2, events.as_ptr(), size) } {
            2 => Ok(()),
            n => {
                if n == 1 {
                    // SAFETY: release a partially delivered key.
                    unsafe {
                        SendInput(1, &events[1], size);
                    }
                }
                Err(Error::InvokeFailed)
            }
        }
    }
}

#[cfg(not(all(windows, target_arch = "x86_64", target_env = "msvc")))]
mod platform {
    use super::*;
    pub(super) fn foreground() -> bool {
        false
    }
    pub(super) fn send(_: Key) -> Result<()> {
        Err(Error::Unsupported)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn each_entry_requires_its_own_prompt_and_respects_throttle() {
        let popup = Object(NonZeroUsize::new(1).unwrap());
        let mut seq = Sequence::default();
        let now = Instant::now();
        seq.scene(7);
        assert_eq!(seq.advance(now, Focus::Dialog(popup)), None);
        seq.scene(3);
        assert_eq!(seq.advance(now, Focus::Loading), None);
        assert_eq!(seq.advance(now, Focus::Dialog(popup)), Some(Key::Escape));
        seq.scene(3);
        assert_eq!(
            seq.advance(now + Duration::from_millis(319), Focus::Confirm(popup)),
            None
        );
        assert_eq!(
            seq.advance(now + DELAY, Focus::Confirm(popup)),
            Some(Key::Enter)
        );
        assert_eq!(seq.advance(now + DELAY, Focus::Confirm(popup)), None);
        seq.scene(1);
        seq.scene(3);
        assert_eq!(seq.advance(now + DELAY, Focus::Dialog(popup)), None);
        assert_eq!(
            seq.advance(now + THROTTLE, Focus::Dialog(popup)),
            Some(Key::Escape)
        );
        seq.scene(2);
        assert_eq!(
            seq.advance(now + THROTTLE + DELAY, Focus::Confirm(popup)),
            None
        );
    }

    #[test]
    fn closing_animation_cannot_receive_enter() {
        let popup = Object(NonZeroUsize::new(1).unwrap());
        let now = Instant::now();
        let mut seq = Sequence::default();
        seq.scene(STORY);
        seq.advance(now, Focus::Dialog(popup));
        seq.advance(now, Focus::Confirm(popup));
        seq.close(popup);
        assert_eq!(seq.advance(now + DELAY, Focus::Confirm(popup)), None);
    }

    #[test]
    fn cancel_choice_and_unrelated_popup_abort_confirmation() {
        let popup = Object(NonZeroUsize::new(1).unwrap());
        let now = Instant::now();
        for focus in [
            Focus::Blocked,
            Focus::Dialog(popup),
            Focus::Loading,
            Focus::Confirm(Object(NonZeroUsize::new(2).unwrap())),
        ] {
            let mut seq = Sequence::default();
            seq.scene(STORY);
            seq.advance(now, Focus::Dialog(popup));
            seq.advance(now, Focus::Confirm(popup));
            assert_eq!(seq.advance(now, focus), None);
            assert_eq!(seq.advance(now + DELAY, Focus::Confirm(popup)), None);
        }
    }
}
