use super::*;
use crate::runtime::{Error, Result};
use neo_game_enhancement::{DisplayId, SecurityId, UnitTarget};
use std::sync::atomic::{AtomicU64, Ordering};

pub(crate) struct Ready;
impl Runtime for Ready {
    fn wait_ready(&self, _: Duration) -> Result<()> {
        Ok(())
    }
}

const ID: FeatureId = FeatureId::Display(DisplayId::E01);

#[test]
fn failed_cleanup_is_visible_and_retried() {
    struct Retry(bool);
    impl Feature for Retry {
        fn id(&self) -> FeatureId {
            ID
        }
        fn configure(&mut self, _: &mut FeatureContext<'_>, _: &Options) -> Result<()> {
            Ok(())
        }
        fn stop(&mut self, _: &mut FeatureContext<'_>) -> Result<()> {
            if std::mem::take(&mut self.0) {
                Err(Error::StateConflict)
            } else {
                Ok(())
            }
        }
    }
    let mut f = Features::initialize(Arc::new(Ready), Duration::from_secs(1)).unwrap();
    f.register(Retry(true)).unwrap();
    f.configure(&Options::default()).unwrap();
    assert_eq!(f.stop(), Err(Error::RestoreIncomplete));
    assert_eq!(
        f.feedback().receipts[&ID].error.as_deref(),
        Some("restore_incomplete")
    );
    f.stop().unwrap();
    assert_eq!(f.feedback().receipts[&ID].error, None);
    f.stop().unwrap();
}
struct Example(Arc<AtomicU64>, Option<Subscription>);
impl Feature for Example {
    fn id(&self) -> FeatureId {
        ID
    }

    fn configure(&mut self, ctx: &mut FeatureContext<'_>, _: &Options) -> Result<()> {
        if self.1.is_some() {
            return Ok(());
        }
        let hits = self.0.clone();
        self.1 = Some(ctx.subscribe(move |event| {
            if matches!(event, Event::Turn(_)) {
                hits.fetch_add(1, Ordering::Relaxed);
            }
        }));
        ctx.out.receipt.value = Some(3.into());
        ctx.out.receipt.message = Some("已订阅".into());
        ctx.out.targets.allies = 2;
        ctx.out.targets.selected = Some(UnitTarget::Ally(1));
        ctx.out.security.counts = Some([1, 2, 3, 4]);
        Ok(())
    }

    fn feedback(&self, out: Output<'_>) {
        out.receipt.hits = self.0.load(Ordering::Relaxed);
    }
    fn stop(&mut self, _: &mut FeatureContext<'_>) -> Result<()> {
        self.1 = None;
        Ok(())
    }
}

#[test]
fn example_registration_feedback_and_stop() {
    let mut f = Features::initialize(Arc::new(Ready), Duration::from_secs(1)).unwrap();
    let count = Arc::<AtomicU64>::default();
    f.register(Example(count.clone(), None)).unwrap();
    assert_eq!(
        f.register(Example(count.clone(), None)),
        Err(Error::DuplicateFeature)
    );
    f.configure(&Options::default()).unwrap();
    f.configure(&Options::default()).unwrap();
    f.events().emit(Event::Turn(1));
    let data = f.feedback();
    assert_eq!(data.receipts[&ID].hits, 1);
    assert_eq!(data.receipts[&ID].value, Some(3.into()));
    assert_eq!(data.receipts[&ID].message.as_deref(), Some("已订阅"));
    assert_eq!(data.targets.selected, Some(UnitTarget::Ally(1)));
    assert_eq!(data.security.counts, Some([1, 2, 3, 4]));
    f.stop().unwrap();
    f.events().emit(Event::Turn(2));
    assert_eq!(count.load(Ordering::Relaxed), 1);
    assert_eq!(f.feedback().receipts[&ID].hits, 1);
}

#[test]
fn timeout_and_security_stub() {
    assert!(matches!(
        Features::initialize(Arc::new(Ready), Duration::ZERO),
        Err(Error::InitTimeout)
    ));
    let mut f = Features::initialize(Arc::new(Ready), Duration::from_secs(1)).unwrap();
    register(&mut f).unwrap();
    let mut options = Options::default();
    options.security.x01 = neo_game_enhancement::X01Mode::Auto;
    assert_eq!(f.configure(&options), Err(Error::RuntimeUnavailable));
    assert_eq!(
        f.feedback().receipts[&FeatureId::Security(SecurityId::X01)]
            .error
            .as_deref(),
        Some("runtime_unavailable")
    );
    options.security = Default::default();
    options.security.x02_other = true;
    assert_eq!(f.configure(&options), Err(Error::RuntimeUnavailable));
    f.rollback(&Options::default()).unwrap();
    let data = f.feedback();
    assert_eq!(
        data.receipts[&FeatureId::Security(SecurityId::X01)].error,
        None
    );
    assert_eq!(
        data.receipts[&FeatureId::Security(SecurityId::X02Other)]
            .error
            .as_deref(),
        Some("runtime_unavailable")
    );
}
