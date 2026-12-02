use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::{LazyLock, Mutex, PoisonError, mpsc};

use dupin_core::Icon;
use rune::{Color, Image, ImageCache, Pixels};

const SCALE: f32 = 2.0;
const MAX_KEPT: usize = 256;

pub use dupin_panel::{INLINE, SymbolSize as Size};

pub const ROW: Size = Size {
    square: crate::ui::ICON_SIZE,
    glyph: 20.0,
};

pub const PANEL: dupin_panel::Icons = dupin_panel::Icons { symbol, icon };

struct Job {
    name: String,
    canvas: u32,
    glyph: u32,
    ink: [u8; 4],
    pixels: Pixels,
}

type Drawing = (u32, u32, [u8; 4]);

#[derive(Default)]
struct Kept {
    symbols: HashMap<String, Vec<(Drawing, Pixels)>>,
    count: usize,
    missing: HashSet<String>,
    images: HashMap<(PathBuf, u32), Image>,
}

static KEPT: LazyLock<Mutex<Kept>> = LazyLock::new(Mutex::default);

static WORKER: LazyLock<mpsc::Sender<Job>> = LazyLock::new(|| {
    let (send, receive) = mpsc::channel::<Job>();
    std::thread::Builder::new()
        .name("dupin-symbols".into())
        .spawn(move || {
            for job in receive {
                if let Some(rgba) = dupin_mac::symbol::rgba(&job.name, job.canvas, job.glyph, job.ink) {
                    job.pixels.set(job.canvas, job.canvas, rgba);
                } else if !dupin_mac::symbol::exists(&job.name) {
                    let mut kept = KEPT.lock().unwrap_or_else(PoisonError::into_inner);
                    if kept.missing.len() >= MAX_KEPT {
                        let Kept {
                            symbols,
                            count,
                            missing,
                            ..
                        } = &mut *kept;
                        for name in missing.drain() {
                            *count -= symbols.remove(&name).map_or(0, |drawings| drawings.len());
                        }
                    }
                    kept.missing.insert(job.name);
                    drop(kept);
                    let side = job.canvas as usize;
                    job.pixels.set(job.canvas, job.canvas, vec![0; side * side * 4]);
                }
            }
        })
        .expect("spawn the symbol worker");
    send
});

static IMAGES: LazyLock<ImageCache> = LazyLock::new(|| ImageCache::new(std::sync::Arc::new(|| {})));

fn pixels(points: f32) -> u32 {
    (points * SCALE).round().max(1.0) as u32
}

fn srgb(color: Color) -> [u8; 4] {
    let byte = |value: f32| (value.clamp(0.0, 1.0) * 255.0).round() as u8;
    let encode = rune::color::srgb_encode;
    [
        byte(encode(color.r)),
        byte(encode(color.g)),
        byte(encode(color.b)),
        byte(color.a),
    ]
}

pub fn symbol(name: &str, size: Size, ink: Color) -> Option<Pixels> {
    let drawing = (
        pixels(size.square),
        pixels(size.glyph).min(pixels(size.square)),
        srgb(ink),
    );
    let mut kept = KEPT.lock().unwrap_or_else(PoisonError::into_inner);
    if kept.missing.contains(name) {
        return None;
    }
    if let Some((_, pixels)) = kept
        .symbols
        .get(name)
        .and_then(|drawings| drawings.iter().find(|(kept, _)| *kept == drawing))
    {
        return Some(pixels.clone());
    }
    if kept.count >= MAX_KEPT {
        kept.symbols.clear();
        kept.count = 0;
    }
    let pixels = Pixels::new();
    kept.symbols
        .entry(name.to_owned())
        .or_default()
        .push((drawing, pixels.clone()));
    kept.count += 1;
    drop(kept);
    let (canvas, glyph, ink) = drawing;
    let _ = WORKER.send(Job {
        name: name.to_owned(),
        canvas,
        glyph,
        ink,
        pixels: pixels.clone(),
    });
    Some(pixels)
}

fn image(path: &Path, square: f32) -> Pixels {
    let key = (path.to_path_buf(), pixels(square));
    let mut kept = KEPT.lock().unwrap_or_else(PoisonError::into_inner);
    if kept.images.len() >= MAX_KEPT && !kept.images.contains_key(&key) {
        kept.images.clear();
    }
    kept.images
        .entry(key)
        .or_insert_with(|| IMAGES.file(path, square, SCALE))
        .pixels()
        .clone()
}

pub fn icon(icon: &Icon, size: Size, ink: Color) -> Option<Pixels> {
    match icon {
        Icon::Symbol(name) => symbol(name, size, ink),
        Icon::Image(path) => Some(image(path, size.square)),
        Icon::File(_) | Icon::Host(_) => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_drawing_is_kept_by_name_size_and_colour() {
        let ink = Color {
            r: 1.0,
            g: 0.0,
            b: 0.0,
            a: 1.0,
        };
        let id = |pixels: Option<Pixels>| pixels.unwrap().signature().0;
        let first = id(symbol("moon.fill", ROW, ink));
        assert_eq!(id(symbol("moon.fill", ROW, ink)), first);
        assert_ne!(id(symbol("moon.fill", ROW, ink.alpha(0.5))), first);
        assert_ne!(id(symbol("moon.fill", INLINE, ink)), first);
        assert_ne!(id(symbol("sun.max", ROW, ink)), first);
        assert_eq!(srgb(ink), [255, 0, 0, 255]);
    }

    #[test]
    fn a_name_the_system_lacks_is_missing_once_drawn() {
        let pixels = symbol("no.such.symbol.anywhere", INLINE, Color::WHITE).unwrap();
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
        while pixels.size() == (0, 0) {
            assert!(std::time::Instant::now() < deadline, "the worker answers");
            std::thread::yield_now();
        }
        assert!(symbol("no.such.symbol.anywhere", INLINE, Color::WHITE).is_none());
        assert!(symbol("no.such.symbol.anywhere", ROW, Color::BLACK).is_none());
    }
}
