mod native;

use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Duration;

const PAD: usize = 8;
const WIDTH: usize = 192 + PAD * 2;
const HEIGHT: usize = 176 + PAD * 2;

// Each bit describes a 4x4 cell in the right-aligned HUD text, least significant bit on the left.
struct Label {
    x: usize,
    columns: usize,
    rows: [u64; 8],
}

// Exit is also present while tipping. Only accept both labels from the same language.
const CHOICES: [(Label, Label); 2] = [
    (
        Label {
            x: 58,
            columns: 33,
            rows: [0, 0x1da8fe5ce, 0x5eadbd5a, 0x1daedbd62, 0x5aedbd62, 0x5eadb55a, 0x1ccada5ce, 0],
        },
        Label {
            x: 136,
            columns: 14,
            rows: [0, 0x1d57, 0x971, 0x937, 0x931, 0x951, 0x957, 0],
        },
    ),
    (
        Label {
            x: 0,
            columns: 48,
            rows: [
                0x03008623884e, 0x175aaf739dfe, 0x127beb5ab57a, 0x7279cb5ab5fa,
                0x525beb5ab47a, 0x725aa977dc7a, 0x3240a127c802, 0x000000044000,
            ],
        },
        Label {
            x: 92,
            columns: 25,
            rows: [0, 0xf76a2f, 0xb5b22b, 0xb5b2ef, 0xb5b2ab, 0xb5b2ab, 0xf74aef, 0x900000],
        },
    ),
];

fn label_matches(bgra: &[u8], x: usize, y: usize, columns: usize, rows: &[u64; 8]) -> bool {
    let mut errors = 0;
    for (row, &expected) in rows.iter().enumerate() {
        let mut mask = 0u64;
        for col in 0..columns {
            let mut white = 0;
            for dy in 0..4 {
                let start = ((y + row * 4 + dy) * WIDTH + x + col * 4) * 4;
                for pixel in bgra[start..start + 16].chunks_exact(4) {
                    if pixel[..3].iter().all(|&c| c > 175) {
                        white += 1;
                    }
                }
            }
            mask |= u64::from(white >= 8) << col;
        }
        errors += (mask ^ expected).count_ones();
        if errors > columns as u32 {
            return false;
        }
    }
    true
}

fn visible(bgra: &[u8]) -> bool {
    if bgra.len() != WIDTH * HEIGHT * 4 {
        return false;
    }
    // Resampling a small window shifts glyphs by a few reference pixels.
    // The VIP row can push Continue or both labels up by one line.
    let near = |label: &Label, y: usize| {
        let x = label.x + PAD;
        (y + PAD - 5..=y + PAD + 5).any(|top| {
            (x - 4..=x + 4).any(|left| label_matches(bgra, left, top, label.columns, &label.rows))
        })
    };
    CHOICES.iter().any(|(resume, exit)| {
        let bottom = near(exit, 140);
        (bottom && near(resume, 72)) || ((bottom || near(exit, 71)) && near(resume, 3))
    })
}

pub(super) fn native_choice(labels: &str) -> bool {
    let mut resume = false;
    let mut exit = false;
    for text in labels.split(" | ") {
        match text.trim().to_uppercase().as_str() {
            "CONTINUE" | "ПРОДОЛЖИТЬ" => resume = true,
            "EXIT" | "ВЫХОД" => exit = true,
            _ => {}
        }
    }
    resume && exit
}

pub(crate) use native::{Rows, install};

const SAMPLE_TTL_MS: u64 = 250;

#[derive(Default)]
pub(super) struct Watcher {
    // Zero means closed. The watcher starts at least one second into a dance.
    confirmed_at: Arc<AtomicU64>,
    pub(super) pool_at: Arc<AtomicU64>,
}

#[derive(Default)]
struct Detector {
    previous_pixels: bool,
    last_native: Option<u64>,
}

impl Detector {
    fn update(&mut self, now: u64, rows: Rows, pool_at: u64, sample: impl FnOnce() -> bool) -> Option<u64> {
        if let Some(choice) = rows.choice() {
            self.previous_pixels = false;
            self.last_native = Some(now);
            return choice.then_some(now);
        }
        // A missing pair ends the choice immediately. Keep stale fallbacks from
        // reopening it while the native HUD is switching to the next dance.
        if self.last_native.is_some_and(|at| now.saturating_sub(at) <= SAMPLE_TTL_MS) {
            return None;
        }
        if pool_at != 0 && now.saturating_sub(pool_at) < SAMPLE_TTL_MS {
            self.previous_pixels = false;
            return Some(pool_at);
        }
        let matched = sample();
        let open = self.previous_pixels && matched;
        self.previous_pixels = matched;
        open.then_some(now)
    }
}

impl Watcher {
    pub(super) fn start(club: &'static str) -> Self {
        let watcher = Self::default();
        let session = Arc::downgrade(&watcher.confirmed_at);
        let hud = native::watch();
        let pool_state = Arc::clone(&watcher.pool_at);
        let result = std::thread::Builder::new().name("encore-choice".into()).spawn(move || {
            let mut detector = Detector::default();
            while session.strong_count() > 0 {
                let (rows, now) = hud.take(crate::now_ms());
                let confirmed = detector.update(now, rows, pool_state.load(Ordering::Acquire), || {
                    crate::vip_hud::sample(296 + PAD as i32, -304 - PAD as i32, WIDTH, HEIGHT, |pixels| {
                        Some(visible(pixels))
                    }).unwrap_or(false)
                });
                let Some(state) = session.upgrade() else { break };
                let open = confirmed.is_some();
                let was_open = state.swap(confirmed.unwrap_or(0), Ordering::AcqRel) != 0;
                if was_open != open {
                    tracing::info!("intimacy[club-patron]: {club} Continue/Exit HUD visible={open}");
                }
                drop(state);
                std::thread::sleep(Duration::from_millis(100));
            }
        });
        if let Err(e) = result {
            tracing::warn!("intimacy[club-patron]: {club} HUD watcher failed: {e}");
        }
        watcher
    }

    pub(super) fn open(&self) -> bool {
        self.confirmed_since(0)
    }

    pub(super) fn confirmed_since(&self, since: u64) -> bool {
        let at = self.confirmed_at.load(Ordering::Acquire);
        at != 0 && at >= since && crate::now_ms().saturating_sub(at) < SAMPLE_TTL_MS
    }

    #[cfg(test)]
    pub(super) fn set_confirmation(&self, at: u64) {
        self.confirmed_at.store(at, Ordering::Release);
    }
}

#[test]
fn localized_choice_needs_both_labels() {
    assert!(native_choice("Exit | CONTINUE | Cleo"));
    assert!(!native_choice("TIP ($10) | EXIT"));
    assert!(!native_choice("Continue"));
    assert!(native_choice("Выход | Продолжить | ЛЭЙСИ"));
    assert!(!native_choice("ДАТЬ ЧАЕВЫЕ (10 $) | ВЫХОД"));
    assert!(!native_choice("Продолжить"));
    assert!(!visible(&[]));
    assert!(!visible(&vec![0; WIDTH * HEIGHT * 4]));
    assert!(!visible(&vec![255; WIDTH * HEIGHT * 4]));
}

#[test]
fn offer_row_can_move_native_choices_but_cannot_replace_them() {
    fn draw(image: &mut [u8], label: &Label, y: usize) {
        for (row, bits) in label.rows.iter().enumerate() {
            for col in 0..label.columns {
                if bits & (1 << col) != 0 {
                    for dy in 0..4 {
                        let start = ((PAD + y + row * 4 + dy) * WIDTH + PAD + label.x + col * 4) * 4;
                        image[start..start + 16].fill(255);
                    }
                }
            }
        }
    }
    for (i, (resume, exit)) in CHOICES.iter().enumerate() {
        for (top, bottom) in [(72, 140), (3, 140), (3, 71), (2, 70), (4, 72)] {
            let mut image = vec![0; WIDTH * HEIGHT * 4];
            draw(&mut image, exit, bottom);
            assert!(!visible(&image));
            draw(&mut image, resume, top);
            assert!(visible(&image));
            image[(bottom + PAD) * WIDTH * 4..].fill(0);
            assert!(!visible(&image));
            draw(&mut image, &CHOICES[1 - i].1, bottom);
            assert!(!visible(&image));
        }
    }
}

#[test]
fn native_controls_override_pixels_and_expire_between_dances() {
    let choice = Rows::from_controls(&[0x255, 0x82]);
    let tip = Rows::from_controls(&[0xad, 0x82]);
    let missing = Rows::default();
    let mut detector = Detector::default();
    assert_eq!(detector.update(0, missing, 0, || true), None);
    assert_eq!(detector.update(100, missing, 0, || true), Some(100));
    assert_eq!(detector.update(200, tip, 0, || panic!()), None);
    assert_eq!(detector.update(300, choice, 0, || panic!()), Some(300));
    assert_eq!(detector.update(500, missing, 0, || panic!()), None);
    assert_eq!(detector.update(600, missing, 0, || false), None);
    assert_eq!(detector.update(700, choice, 0, || panic!()), Some(700));
    assert_eq!(detector.update(800, tip, 800, || panic!()), None);
}

#[test]
fn a_missing_continue_row_closes_the_choice_on_the_first_sample() {
    for end in [Rows::default(), Rows::from_controls(&[0x82]), Rows::from_controls(&[0xad, 0x82])] {
        let mut detector = Detector::default();
        let choice = Rows::from_controls(&[0x255, 0x82]);
        assert_eq!(detector.update(1500, choice, 0, || false), Some(1500));
        assert_eq!(detector.update(1600, end, 0, || false), None);
        assert_eq!(detector.update(1700, end, 1500, || true), None);
        assert_eq!(detector.update(1800, choice, 0, || false), Some(1800));
    }
}

#[test]
fn losing_the_native_feed_requires_two_fresh_matches() {
    let mut detector = Detector::default();
    let missing = Rows::default();
    let tip = Rows::from_controls(&[0xad, 0x82]);
    assert_eq!(detector.update(0, missing, 0, || true), None);
    assert_eq!(detector.update(100, tip, 0, || panic!()), None);
    assert_eq!(detector.update(400, missing, 0, || true), None);
    assert_eq!(detector.update(500, missing, 0, || true), Some(500));
    assert_eq!(detector.update(600, missing, 560, || panic!()), Some(560));
    assert_eq!(detector.update(700, missing, 0, || true), None);
    assert_eq!(detector.update(810, missing, 560, || false), None);
}
