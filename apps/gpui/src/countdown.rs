//! Waits that stop while they are held and go on with what they had left, as a toast's does while
//! the pointer is over it, the same as the Mac app's `Countdown`.

use std::time::{Duration, Instant};

use gpui_kit::*;

type Fire<T> = Box<dyn FnOnce(&mut T, &mut Context<T>)>;

/// Where an entity keeps one of its countdowns.
pub type Pick<T> = fn(&mut T) -> &mut Countdown<T>;

pub struct Countdown<T> {
    left: Duration,
    /// When it last set off, while it runs.
    started: Option<Instant>,
    fire: Option<Fire<T>>,
    held: bool,
    /// Tells a timer set off before the last start, hold or cancel that it is stale.
    run: u64,
}

impl<T> Default for Countdown<T> {
    fn default() -> Self {
        Self { left: Duration::ZERO, started: None, fire: None, held: false, run: 0 }
    }
}

impl<T: 'static> Countdown<T> {
    pub fn start(
        this: &mut T,
        pick: Pick<T>,
        lasting: Duration,
        fire: impl FnOnce(&mut T, &mut Context<T>) + 'static,
        cx: &mut Context<T>,
    ) {
        let countdown = pick(this);
        countdown.left = lasting;
        countdown.started = None;
        countdown.fire = Some(Box::new(fire));
        countdown.run += 1;
        Self::run(this, pick, cx);
    }

    pub fn cancel(&mut self) {
        self.fire = None;
        self.started = None;
        self.run += 1;
    }

    pub fn hold(this: &mut T, pick: Pick<T>, held: bool, cx: &mut Context<T>) {
        let countdown = pick(this);
        countdown.held = held;
        if !held {
            return Self::run(this, pick, cx);
        }
        let Some(started) = countdown.started.take() else { return };
        countdown.run += 1;
        countdown.left = countdown.left.saturating_sub(started.elapsed());
    }

    fn run(this: &mut T, pick: Pick<T>, cx: &mut Context<T>) {
        let countdown = pick(this);
        if countdown.held || countdown.fire.is_none() || countdown.started.is_some() {
            return;
        }
        countdown.run += 1;
        countdown.started = Some(Instant::now());
        let (run, wait) = (countdown.run, countdown.left);
        cx.spawn(async move |this, cx| {
            cx.background_executor().timer(wait).await;
            let _ = this.update(cx, |this, cx| {
                let countdown = pick(this);
                if countdown.run != run || countdown.started.take().is_none() {
                    return;
                }
                let Some(fire) = countdown.fire.take() else { return };
                fire(this, cx);
                cx.notify();
            });
        })
        .detach();
    }
}
