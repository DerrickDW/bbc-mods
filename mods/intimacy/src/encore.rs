use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

const PAD: usize = 8;
const WIDTH: usize = 192 + PAD * 2;
const HEIGHT: usize = 176 + PAD * 2;

// Each bit describes a 4x4 cell in the Russian HUD label, least significant bit on the left.
// The exit row alone is also present while tipping, so both labels must match.
const CONTINUE: [u64; 8] = [
    0x03008623884e, 0x175aaf739dfe, 0x127beb5ab57a, 0x7279cb5ab5fa,
    0x525beb5ab47a, 0x725aa977dc7a, 0x3240a127c802, 0x000000044000,
];
const EXIT: [u64; 8] = [
    0, 0xf76a2f, 0xb5b22b, 0xb5b2ef, 0xb5b2ab, 0xb5b2ab, 0xf74aef, 0x900000,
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
    // The X/G row can push Continue or both labels up by one line.
    let near = |x: usize, y: usize, columns, rows: &[u64; 8]| {
        (y + PAD - 5..=y + PAD + 5).any(|top| {
            (x + PAD - 4..=x + PAD + 4).any(|left| label_matches(bgra, left, top, columns, rows))
        })
    };
    let exit = near(92, 140, 25, &EXIT);
    (exit && near(0, 72, 48, &CONTINUE))
        || ((exit || near(92, 71, 25, &EXIT)) && near(0, 3, 48, &CONTINUE))
}

pub(super) fn native_choice(labels: &str) -> bool {
    let mut resume = false;
    let mut exit = false;
    for text in labels.split(" | ") {
        match text.trim().to_uppercase().as_str() {
            "ПРОДОЛЖИТЬ" => resume = true,
            "ВЫХОД" => exit = true,
            _ => {}
        }
    }
    resume && exit
}

pub(super) struct Watcher(Arc<AtomicBool>);

impl Watcher {
    pub(super) fn start(club: &'static str) -> Self {
        let flag = Arc::new(AtomicBool::new(false));
        let session = Arc::downgrade(&flag);
        let result = std::thread::Builder::new().name("encore-choice".into()).spawn(move || {
            let mut previous = false;
            while session.strong_count() > 0 {
                let matched = crate::vip_hud::sample(296 + PAD as i32, -304 - PAD as i32, WIDTH, HEIGHT, |pixels| {
                    Some(visible(pixels))
                }).unwrap_or(false);
                let Some(state) = session.upgrade() else { break };
                let open = previous && matched;
                if state.swap(open, Ordering::AcqRel) != open {
                    tracing::info!("intimacy[club-patron]: {club} Continue/Exit HUD visible={open}");
                }
                drop(state);
                previous = matched;
                std::thread::sleep(Duration::from_millis(100));
            }
        });
        if let Err(e) = result {
            tracing::warn!("intimacy[club-patron]: {club} HUD watcher failed: {e}");
        }
        Self(flag)
    }

    pub(super) fn open(&self) -> bool {
        self.0.load(Ordering::Acquire)
    }
}

#[test]
fn russian_choice_needs_both_labels() {
    assert!(native_choice("Выход | Продолжить | ЛЭЙСИ"));
    assert!(!native_choice("ДАТЬ ЧАЕВЫЕ (10 $) | ВЫХОД"));
    assert!(!native_choice("Продолжить"));
    assert!(!visible(&[]));
    assert!(!visible(&vec![0; WIDTH * HEIGHT * 4]));
    assert!(!visible(&vec![255; WIDTH * HEIGHT * 4]));
}

#[test]
fn offer_row_can_move_native_choices_but_cannot_replace_them() {
    fn draw(image: &mut [u8], x: usize, y: usize, rows: [u64; 8]) {
        for (row, bits) in rows.iter().enumerate() {
            for col in 0..48 {
                if bits & (1 << col) != 0 {
                    for dy in 0..4 {
                        let start = ((y + row * 4 + dy) * WIDTH + x + col * 4) * 4;
                        image[start..start + 16].fill(255);
                    }
                }
            }
        }
    }
    for (resume, exit) in [(72, 140), (3, 140), (3, 71), (2, 70), (4, 72)] {
        let mut image = vec![0; WIDTH * HEIGHT * 4];
        draw(&mut image, PAD + 92, PAD + exit, EXIT);
        assert!(!visible(&image));
        draw(&mut image, PAD, PAD + resume, CONTINUE);
        assert!(visible(&image));
        image[(exit + PAD) * WIDTH * 4..].fill(0);
        assert!(!visible(&image));
    }
}
