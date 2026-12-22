mod native;

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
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

pub(super) struct Watcher {
    open: Arc<AtomicBool>,
    pub(super) pool_until: Arc<AtomicU64>,
}

#[derive(Default)]
struct Detector {
    previous_pixels: bool,
    last_native: Option<(u64, bool)>,
}

impl Detector {
    fn update(&mut self, now: u64, rows: Rows, pool: bool, sample: impl FnOnce() -> bool) -> bool {
        if let Some(choice) = rows.choice() {
            self.previous_pixels = false;
            self.last_native = Some((now, choice));
        }
        // Bridge short gaps between rendered frames before consulting fallbacks.
        if let Some((at, choice)) = self.last_native {
            if now.saturating_sub(at) <= 250 {
                return choice;
            }
        }
        if pool {
            self.previous_pixels = false;
            return true;
        }
        let matched = sample();
        let open = self.previous_pixels && matched;
        self.previous_pixels = matched;
        open
    }
}

impl Watcher {
    pub(super) fn start(club: &'static str) -> Self {
        let flag = Arc::new(AtomicBool::new(false));
        let session = Arc::downgrade(&flag);
        let hud = native::watch();
        let pool_until = Arc::new(AtomicU64::new(0));
        let pool_state = Arc::clone(&pool_until);
        let result = std::thread::Builder::new().name("encore-choice".into()).spawn(move || {
            let mut detector = Detector::default();
            while session.strong_count() > 0 {
                let rows = hud.take();
                let now = crate::now_ms();
                let open = detector.update(now, rows, now < pool_state.load(Ordering::Acquire), || {
                    crate::vip_hud::sample(296 + PAD as i32, -304 - PAD as i32, WIDTH, HEIGHT, |pixels| {
                        Some(visible(pixels))
                    }).unwrap_or(false)
                });
                let Some(state) = session.upgrade() else { break };
                if state.swap(open, Ordering::AcqRel) != open {
                    tracing::info!("intimacy[club-patron]: {club} Continue/Exit HUD visible={open}");
                }
                drop(state);
                std::thread::sleep(Duration::from_millis(100));
            }
        });
        if let Err(e) = result {
            tracing::warn!("intimacy[club-patron]: {club} HUD watcher failed: {e}");
        }
        Self { open: flag, pool_until }
    }

    pub(super) fn open(&self) -> bool {
        self.open.load(Ordering::Acquire)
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
    assert!(!detector.update(0, missing, false, || true));
    assert!(detector.update(100, missing, false, || true));
    assert!(!detector.update(200, tip, false, || panic!()));
    assert!(detector.update(300, choice, false, || panic!()));
    assert!(detector.update(500, missing, false, || panic!()));
    assert!(!detector.update(600, missing, false, || false));
    assert!(detector.update(700, choice, false, || panic!()));
    assert!(!detector.update(800, tip, true, || panic!()));
}

#[test]
fn losing_the_native_feed_requires_two_fresh_matches() {
    let mut detector = Detector::default();
    let missing = Rows::default();
    let tip = Rows::from_controls(&[0xad, 0x82]);
    assert!(!detector.update(0, missing, false, || true));
    assert!(!detector.update(100, tip, false, || panic!()));
    assert!(!detector.update(400, missing, false, || true));
    assert!(detector.update(500, missing, false, || true));
    assert!(detector.update(600, missing, true, || panic!()));
    assert!(!detector.update(700, missing, false, || true));
}
