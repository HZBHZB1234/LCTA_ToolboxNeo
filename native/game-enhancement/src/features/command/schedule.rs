use super::*;
use game::{Command, Operation, Stage, WinRate};
use target::Targeting;

enum Outcome {
    Waiting,
    WinRate,
    Current,
}

enum Confirmation {
    Player,
    Automatic,
}

#[derive(Default)]
struct Schedule {
    armed: bool,
    pending: Option<(Command, Instant)>,
    tried: Option<Command>,
    submitted: Option<Command>,
}

impl Schedule {
    fn due(&mut self, key: Command, now: Instant, delay: Duration) -> bool {
        if self.submitted == Some(key) || self.tried == Some(key) {
            return false;
        }
        let since = match self.pending {
            Some((command, since)) if command == key => since,
            _ => {
                self.pending = Some((key, now));
                now
            }
        };
        now.saturating_duration_since(since) >= delay
    }

    fn claim(&mut self, key: Command) -> Result<()> {
        if self.submitted == Some(key) {
            return Err(Error::StateConflict);
        }
        self.pending = None;
        self.armed = false;
        self.submitted = Some(key);
        Ok(())
    }
}

#[derive(Default)]
pub(super) struct Status {
    hits: u64,
    error: Option<Error>,
    message: Option<&'static str>,
    count: Option<usize>,
}

impl Status {
    fn notice(&mut self, message: &'static str) {
        self.error = None;
        self.message = Some(message);
    }

    fn hit(&mut self, message: &'static str) {
        self.hits = self.hits.saturating_add(1);
        self.notice(message);
    }

    fn fail(&mut self, error: Error, message: &'static str) {
        self.error = Some(error);
        self.message = Some(message);
        self.count = None;
    }

    pub fn report(&self, receipt: &mut Receipt) {
        receipt.hits = self.hits;
        if receipt.error.is_none() {
            receipt.error = self.error.map(|e| e.to_string());
            if let Some(msg) = self.message {
                receipt.message = Some(msg.into());
            }
            if let Some(n) = self.count {
                receipt.value = Some(n.into());
            }
        }
    }

    pub fn clear(&mut self) {
        *self = Self {
            hits: self.hits,
            ..Self::default()
        };
    }
}

#[derive(Default)]
pub(super) struct State {
    schedule: Schedule,
    epoch: u64,
    pub driven: bool,
    pub win: Option<WinRate>,
    pub delay: Option<Duration>,
    pub targets: Option<Targeting>,
    pub battle: Status,
    pub submit: Status,
    pub target: Status,
}

impl State {
    pub fn sync(&mut self, epoch: u64) {
        if self.epoch != epoch {
            self.epoch = epoch;
            self.schedule = Schedule::default();
        }
    }

    pub fn round(&mut self) {
        if self.win.is_some() {
            self.schedule.armed = true;
        }
    }

    pub fn cancel_win(&mut self) {
        self.win = None;
        self.schedule.armed = false;
        if self.delay.is_none() {
            self.schedule.pending = None;
        }
        self.battle.clear();
    }

    pub fn set_delay(&mut self, delay: Option<Duration>) {
        if self.delay != delay {
            // Turning off a shared countdown must not turn the same job
            // into a zero-delay M18 submission on the very next frame.
            if delay.is_none() && self.schedule.pending.is_some() {
                self.schedule.armed = false;
            }
            self.delay = delay;
            self.schedule.pending = None;
            self.submit.clear();
        }
    }

    pub fn player_confirmation(&mut self, rt: &dyn Runtime, stage: &Stage, receiver: Option<u64>) {
        match stage.current(rt) {
            Ok(Some(key)) if receiver == Some(key.stage.0.get() as u64) => {
                // The original player command must still run even if A30 fails.
                let _ = self.confirm(rt, stage, key, Confirmation::Player);
            }
            Ok(_) => {}
            Err(e) => self.target.fail(e, "无法核对指挥阶段，已跳过指定目标"),
        }
    }

    fn confirm(
        &mut self,
        rt: &dyn Runtime,
        stage: &Stage,
        key: Command,
        source: Confirmation,
    ) -> Result<()> {
        let mut submit = || {
            if matches!(source, Confirmation::Automatic) {
                self.schedule.claim(key)?;
                stage.submit(rt, key)?;
            }
            Ok(())
        };
        if let Some(targets) = &self.targets {
            match targets.assign(rt, stage, key, submit) {
                Ok(n) => {
                    self.target.count = Some(n);
                    self.target.hit("我方行动已指向首个存活敌人");
                }
                Err(e) => {
                    self.target
                        .fail(e, "缺少存活敌人或可用槽位，或指定目标和提交未完成");
                    return Err(e);
                }
            }
        } else {
            submit()?;
        }
        Ok(())
    }

    pub fn tick(
        &mut self,
        rt: &dyn Runtime,
        stage: &Stage,
        op: &Operation,
        ui: Object,
        now: Instant,
    ) {
        let select = self.schedule.armed && self.win.is_some();
        if !select && self.delay.is_none() {
            return;
        }
        match self.advance(rt, stage, op, ui, now) {
            Ok(Outcome::Waiting) => {}
            Ok(outcome) => {
                if matches!(outcome, Outcome::WinRate) {
                    self.battle.hit("已按胜率选择并提交指挥");
                }
                if self.delay.is_some() {
                    self.submit.hit("已自动提交本次指挥");
                }
            }
            Err(e) => {
                self.schedule.pending = None;
                if select {
                    self.battle.fail(e, "自动战斗未完成，请检查当前指挥和目标");
                }
                if self.delay.is_some() {
                    self.submit.fail(e, "自动提交未完成，请检查当前指挥和目标");
                }
            }
        }
    }

    fn advance(
        &mut self,
        rt: &dyn Runtime,
        stage: &Stage,
        op: &Operation,
        ui: Object,
        now: Instant,
    ) -> Result<Outcome> {
        let Some(key) = stage.current(rt)? else {
            self.schedule.pending = None;
            return Ok(Outcome::Waiting);
        };
        if !self.schedule.due(key, now, self.delay.unwrap_or_default()) || op.busy(rt, ui)? {
            return Ok(Outcome::Waiting);
        }
        let empty = op.empty(rt, ui)?;
        let win = self.win.as_ref().filter(|_| self.schedule.armed);
        if empty && win.is_none() {
            self.submit.notice("等待选择可提交的行动");
            return Ok(Outcome::Waiting);
        }
        self.schedule.pending = None;
        self.schedule.armed = false;
        if win.is_some() && !empty {
            self.battle.notice("已有选择，保留当前指挥");
            if self.delay.is_none() {
                return Ok(Outcome::Waiting);
            }
        }

        // Mark before any mutating call. A failed selection/target will not
        // loop on LateUpdate. A31 can still submit a corrected command.
        self.schedule.tried = Some(key);
        let outcome = if let Some(win) = win.filter(|_| empty) {
            win.select(rt, ui)?;
            if op.busy(rt, ui)? || op.empty(rt, ui)? || stage.current(rt)? != Some(key) {
                return Err(Error::FeatureFailed);
            }
            Outcome::WinRate
        } else {
            Outcome::Current
        };
        self.confirm(rt, stage, key, Confirmation::Automatic)?;
        Ok(outcome)
    }

    pub fn manual(&mut self, rt: &dyn Runtime, receipt: &mut Receipt) -> Result<()> {
        receipt.message = Some("当前不在可操作的指挥阶段".into());
        let stage = Stage::bind(rt)?;
        let key = stage.current(rt)?.ok_or(Error::FeatureFailed)?;
        receipt.message = Some("本次指挥已经提交或正在操作中".into());
        if self.schedule.submitted == Some(key) {
            return Err(Error::StateConflict);
        }
        let op = Operation::bind(rt)?;
        let ui = op.current(rt)?;
        if op.busy(rt, ui)? {
            return Err(Error::StateConflict);
        }
        if op.empty(rt, ui)? {
            receipt.message = Some("尚未选择可提交的行动".into());
            return Err(Error::FeatureFailed);
        }
        self.schedule.claim(key)?;
        receipt.message = Some("提交失败，指挥阶段未推进或已变化".into());
        stage.submit(rt, key)?;
        receipt.hits = 1;
        receipt.message = Some("已手动提交本次指挥".into());
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::num::NonZeroUsize;

    fn key(round: i32) -> Command {
        let token = Object(NonZeroUsize::MIN);
        Command {
            stage: token,
            model: token,
            wave: 0,
            round,
        }
    }

    #[test]
    fn zero_maximum_cancel_manual_and_next_round() {
        let now = Instant::now();
        let delay = Duration::from_millis(5000);
        let mut state = State::default();
        state.set_delay(Some(delay));
        assert!(!state.schedule.due(key(1), now, delay));
        state.set_delay(Some(delay));
        assert!(!state
            .schedule
            .due(key(1), now + Duration::from_millis(4999), delay));
        assert!(state.schedule.due(key(1), now + delay, delay));
        state.set_delay(None);
        assert!(state.schedule.pending.is_none());
        state.set_delay(Some(delay));
        assert!(!state.schedule.due(key(1), now + delay, delay));
        assert!(!state.schedule.due(key(2), now + delay + delay, delay));
        state.schedule.claim(key(2)).unwrap();
        assert!(!state
            .schedule
            .due(key(2), now + delay + delay + delay, delay));
        assert_eq!(state.schedule.claim(key(2)), Err(Error::StateConflict));
        assert!(state.schedule.due(key(3), now, Duration::ZERO));
        state.schedule.claim(key(3)).unwrap();
        assert!(!state.schedule.due(key(3), now, Duration::ZERO));
        state.sync(1);
        assert!(state.schedule.due(key(3), now, Duration::ZERO));
    }
}
