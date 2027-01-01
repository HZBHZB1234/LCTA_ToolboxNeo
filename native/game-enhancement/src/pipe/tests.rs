use super::*;
use crate::{
    features::{tests::Ready, Feature, FeatureContext},
    runtime::Error,
};
use neo_game_enhancement::{Action, DisplayId, FeatureId, ModId, Options};
use std::{
    sync::{
        atomic::{AtomicU32, Ordering},
        Arc,
    },
    time::Duration,
};

struct Example(FeatureId, Arc<AtomicU32>);
impl Feature for Example {
    fn id(&self) -> FeatureId {
        self.0
    }
    fn configure(&mut self, _: &mut FeatureContext<'_>, options: &Options) -> Result<()> {
        if options.display.shake_percent == 42 {
            return Err(Error::Unsupported);
        }
        Ok(())
    }
    fn action(&mut self, ctx: &mut FeatureContext<'_>, _: &Action) -> Result<()> {
        ctx.out.receipt.hits += 1;
        self.1.fetch_add(1, Ordering::Relaxed);
        Ok(())
    }
}

fn setup() -> (Session, Arc<AtomicU32>) {
    let mut features = Features::initialize(Arc::new(Ready), Duration::from_secs(1)).unwrap();
    let count = Arc::<AtomicU32>::default();
    for id in [
        FeatureId::Mod(ModId::M08),
        FeatureId::Display(DisplayId::E02),
    ] {
        features.register(Example(id, count.clone())).unwrap();
    }
    (Session::new(features).unwrap(), count)
}

#[test]
fn default_configuration_failure_does_not_block_session_start() {
    struct DefaultFails;
    impl Feature for DefaultFails {
        fn id(&self) -> FeatureId {
            FeatureId::Mod(ModId::M19)
        }
        fn configure(&mut self, _: &mut FeatureContext<'_>, _: &Options) -> Result<()> {
            Err(Error::Unsupported)
        }
    }
    let mut features = Features::initialize(Arc::new(Ready), Duration::from_secs(1)).unwrap();
    features.register(DefaultFails).unwrap();
    let session = Session::new(features).unwrap();
    assert_eq!(session.state, SessionState::Running);
    assert_eq!(
        session.features.feedback().receipts[&FeatureId::Mod(ModId::M19)]
            .error
            .as_deref(),
        Some("unsupported")
    );
}

#[test]
fn partial_action_failure_cannot_be_replayed() {
    let (mut s, count) = setup();
    s.receive(Message::Hello);
    let mut r = request(1, true);
    // The registered module below has no action implementation.
    struct Fails;
    impl Feature for Fails {
        fn id(&self) -> FeatureId {
            FeatureId::Mod(ModId::M19)
        }
        fn configure(&mut self, _: &mut FeatureContext<'_>, _: &Options) -> Result<()> {
            Ok(())
        }
    }
    s.features.register(Fails).unwrap();
    r.actions.push(Action::M19 {});
    for _ in 0..2 {
        assert!(matches!(
            s.receive(Message::Apply(r.clone())),
            Message::Rejected { .. }
        ));
    }
    assert_eq!(s.state, SessionState::Failed);
    assert_eq!(count.load(Ordering::Relaxed), 1);
    assert_eq!(s.active.generation, 0);
}

fn request(generation: u64, confirmed: bool) -> ApplyRequest {
    ApplyRequest {
        generation,
        confirmed,
        draft: Default::default(),
        actions: vec![Action::M08 {}],
    }
}

#[test]
fn frames_are_bounded_versioned_and_streaming() {
    let mut lines = Lines::default();
    let mut frames = Vec::new();
    let a = Message::Hello;
    let b = Message::Apply(request(2, true));
    let stream = a.to_line().unwrap().replace('\n', "\r\n") + &b.to_line().unwrap();
    for byte in stream.bytes() {
        if let Some(message) = lines.push(byte).unwrap() {
            frames.push(message);
        }
    }
    assert_eq!(frames, [a, b]);
    let invalid = b"{\"version\":0,\"message\":{\"type\":\"hello\"}}\n";
    assert_eq!(
        invalid.iter().try_for_each(|&b| lines.push(b).map(drop)),
        Err(Error::InvalidArgument)
    );
    for _ in 0..MAX_LINE {
        assert_eq!(lines.push(b' '), Ok(None));
    }
    assert_eq!(lines.push(b'\n'), Err(Error::StateLimit));
}

#[test]
fn handshake_confirmation_generation_pause_and_emergency_stop() {
    use Message::*;
    let (mut s, count) = setup();
    let apply = Apply(request(3, true));
    assert!(matches!(
        s.receive(apply.clone()),
        Rejected { generation: 3, .. }
    ));
    assert_eq!(
        s.receive(Hello),
        Welcome {
            state: SessionState::Running
        }
    );
    assert!(matches!(s.receive(Subscribe), Snapshot(_)));
    assert_eq!(
        s.receive(Heartbeat { sequence: 7 }),
        Heartbeat { sequence: 7 }
    );
    assert!(
        matches!(s.receive(Apply(request(2, false))), Rejected { errors, .. } if errors[0].field=="confirmed")
    );
    assert_eq!(s.receive(apply.clone()), Applied { generation: 3 });
    assert!(matches!(s.receive(apply), Rejected { errors, .. } if errors[0].field=="generation"));
    assert!(
        matches!(s.receive(Pause { paused: true }), Snapshot(p) if p.state==SessionState::Paused)
    );
    assert!(matches!(
        s.receive(Apply(request(4, true))),
        Rejected { .. }
    ));
    assert!(matches!(s.receive(Pause { paused: false }), Snapshot(p) if p.active.generation==3));
    assert_eq!(count.load(Ordering::Relaxed), 1);
    let snap = s.receive(Subscribe);
    assert_eq!(Message::from_line(&snap.to_line().unwrap()).unwrap(), snap);
    assert!(
        matches!(snap, Snapshot(p) if p.feedback.receipts[&FeatureId::Mod(ModId::M08)].hits==1)
    );
    for msg in [EmergencyStop, Stop] {
        assert!(matches!(s.receive(msg), Snapshot(p) if p.state==SessionState::Stopped));
    }
    assert!(matches!(
        s.receive(Apply(request(4, true))),
        Rejected { .. }
    ));
}

#[test]
fn feature_configure_failure_is_isolated_and_actions_still_run() {
    let (mut s, count) = setup();
    s.receive(Message::Hello);

    // Validation still rejects before any feature is configured.
    let mut invalid = request(1, true);
    invalid.draft.display.shake_percent = Some(111);
    assert!(matches!(
        s.receive(Message::Apply(invalid)),
        Message::Rejected { .. }
    ));
    assert_eq!(s.active, ActiveOptions::default());
    assert_eq!(count.load(Ordering::Relaxed), 0);

    // E02's fake configure fails, but M08 still configures and its action runs.
    let mut r = request(1, true);
    r.draft.display.shake_percent = Some(42);
    assert_eq!(
        s.receive(Message::Apply(r)),
        Message::Applied { generation: 1 }
    );
    assert_eq!(s.active.options.display.shake_percent, 42);
    assert_eq!(count.load(Ordering::Relaxed), 1);
    assert_eq!(
        s.features
            .feedback()
            .receipts[&FeatureId::Display(DisplayId::E02)]
            .error
            .as_deref(),
        Some("unsupported")
    );
    assert_eq!(s.state, SessionState::Running);
}
