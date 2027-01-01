//! Several sizes of one image, so that a phone does not download what a large screen needs.
//!
//! Make them once, when the image arrives, and never from a public address: whoever asks for sizes would spend your processor.

use std::io::Cursor;
use std::sync::Arc;

use fast_image_resize as fir;
use image::codecs::{jpeg::JpegDecoder, png::PngDecoder, webp::WebPDecoder};
use image::{DynamicImage, ImageDecoder, ImageError, RgbaImage};
use maud::{Html, html};
use tokio::sync::Semaphore;

/// The largest image that is opened: 40 megapixels, which take 160 MB of memory while they are worked on.
pub const MAX_PIXELS: u64 = 40_000_000;

/// One size of an image, in WebP.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Version {
    /// In pixels.
    pub width: u32,
    /// In pixels.
    pub height: u32,
    /// The file.
    pub bytes: Vec<u8>,
}

/// An image as a person sees it, already turned, and its sizes from the smallest to the largest.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Photo {
    /// In pixels.
    pub width: u32,
    /// In pixels.
    pub height: u32,
    /// Only the ones that weigh less than the original. An animation has none.
    pub versions: Vec<Version>,
}

/// An image without versions.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum Unreadable {
    /// It is not a PNG, JPEG, GIF or WebP.
    #[error("no es una imagen PNG, JPG, GIF o WebP")]
    Format,
    /// Its bytes make no sense.
    #[error("la imagen está dañada")]
    Damaged,
    /// More than `MAX_PIXELS`.
    #[error("la imagen tiene demasiados pixeles")]
    TooBig,
}

/// Makes the sizes. Cloning it is cheap, and every clone shares the same turns.
#[derive(Debug, Clone)]
pub struct Images {
    widths: Arc<[u32]>,
    quality: u8,
    turns: Arc<Semaphore>,
}

impl Default for Images {
    fn default() -> Self {
        Self::new()
    }
}

impl Images {
    /// Widths of 320, 640, 960, 1280 and 1920 pixels, quality 75, and two images at a time.
    pub fn new() -> Self {
        Self { widths: Arc::new([320, 640, 960, 1280, 1920]), quality: 75, turns: Arc::new(Semaphore::new(2)) }
    }
    /// Other widths, in pixels. Zero does not count.
    pub fn widths(mut self, widths: &[u32]) -> Self {
        let mut w: Vec<u32> = widths.iter().copied().filter(|w| *w > 0).collect();
        w.sort_unstable();
        w.dedup();
        self.widths = w.into();
        self
    }
    /// From 1 to 100. Above 85 the files grow and almost nobody sees the difference.
    pub fn quality(mut self, quality: u8) -> Self {
        self.quality = quality.clamp(1, 100);
        self
    }
    /// How many images are worked on at once. The rest wait, so that uploads leave processor and memory for the site.
    pub fn at_once(mut self, n: usize) -> Self {
        self.turns = Arc::new(Semaphore::new(n.max(1)));
        self
    }

    /// Reads an image and makes its sizes, out of the threads that answer requests. It never makes an image larger.
    pub async fn make(&self, original: impl Into<bytes::Bytes>) -> Result<Photo, Unreadable> {
        let (me, original) = (self.clone(), original.into());
        // Nobody closes the semaphore...
        let turn = self.turns.clone().acquire_owned().await.map_err(|_| Unreadable::Damaged)?;
        let made = tokio::task::spawn_blocking(move || {
            // The turn goes with the work: if the request is cut, the work goes on...
            let _turn = turn;
            me.make_now(&original)
        });
        made.await.unwrap_or(Err(Unreadable::Damaged))
    }

    /// The same as `make` in this thread, for commands.
    pub fn make_now(&self, original: &[u8]) -> Result<Photo, Unreadable> {
        let (image, color, exact) = match open(original)? {
            Opened::Still { image, color, exact } => (image, color, exact),
            Opened::Moving { width, height } => return Ok(Photo { width, height, versions: vec![] }),
        };
        let (width, height) = (image.width(), image.height());
        let mut versions = vec![];
        // The same width too: a JPEG of the right size still weighs less in WebP...
        for w in self.widths.iter().copied().filter(|w| *w < width).chain(self.widths.last().filter(|l| width <= **l).map(|_| width)) {
            let h = u32::try_from((u64::from(height) * u64::from(w) + u64::from(width) / 2) / u64::from(width)).unwrap_or(height).max(1);
            let bytes = encode(&resize(&image, w, h)?, self.quality, exact, &color).ok_or(Unreadable::Damaged)?;
            if bytes.len() < original.len() {
                versions.push(Version { width: w, height: h, bytes });
            }
        }
        Ok(Photo { width, height, versions })
    }
}

enum Opened {
    Still {
        image: RgbaImage,
        color: Vec<u8>,
        /// The original lost nothing, as a screenshot, so it is worth trying a version that loses nothing either.
        exact: bool,
    },
    Moving {
        width: u32,
        height: u32,
    },
}

fn why(e: ImageError) -> Unreadable {
    match e {
        ImageError::Limits(_) => Unreadable::TooBig,
        ImageError::Unsupported(_) => Unreadable::Format,
        _ => Unreadable::Damaged,
    }
}

fn open(d: &[u8]) -> Result<Opened, Unreadable> {
    match d {
        [0x89, b'P', b'N', b'G', ..] => {
            let p = PngDecoder::new(Cursor::new(d)).map_err(why)?;
            let moving = p.is_apng().map_err(why)?;
            read(p, moving, true)
        }
        [0xff, 0xd8, 0xff, ..] => read(JpegDecoder::new(Cursor::new(d)).map_err(why)?, false, false),
        [b'R', b'I', b'F', b'F', _, _, _, _, b'W', b'E', b'B', b'P', ..] => {
            let p = WebPDecoder::new(Cursor::new(d)).map_err(why)?;
            let moving = p.has_animation();
            read(p, moving, d.get(12..16) == Some(b"VP8L"))
        }
        [b'G', b'I', b'F', b'8', _, _, w, x, h, y, ..] => {
            Ok(Opened::Moving { width: u16::from_le_bytes([*w, *x]).into(), height: u16::from_le_bytes([*h, *y]).into() })
        }
        _ => Err(Unreadable::Format),
    }
}

fn read(mut p: impl ImageDecoder, moving: bool, exact: bool) -> Result<Opened, Unreadable> {
    let (width, height) = p.dimensions();
    if u64::from(width) * u64::from(height) > MAX_PIXELS {
        return Err(Unreadable::TooBig);
    }
    if moving {
        return Ok(Opened::Moving { width, height });
    }
    // Without its color profile, the photo of a recent phone looks dull...
    let color = p.icc_profile().map_err(why)?.unwrap_or_default();
    let turned = p.orientation().map_err(why)?;
    // The profile of a gray or CMYK image speaks of other channels than the ones that are written...
    let color = if p.original_color_type().channel_count() >= 3 && color.get(16..20) == Some(b"RGB ") { color } else { vec![] };
    let mut image = DynamicImage::from_decoder(p).map_err(why)?;
    image.apply_orientation(turned);
    Ok(Opened::Still { image: image.into_rgba8(), color, exact })
}

/// Always with four channels: the library then carries one way of working and not all of them, which is 2 MB less in your program.
fn resize(image: &RgbaImage, w: u32, h: u32) -> Result<RgbaImage, Unreadable> {
    if (w, h) == image.dimensions() {
        return Ok(image.clone());
    }
    let from = fir::images::ImageRef::new(image.width(), image.height(), image, fir::PixelType::U8x4).map_err(|_| Unreadable::Damaged)?;
    let mut to = fir::images::Image::new(w, h, fir::PixelType::U8x4);
    fir::Resizer::new().resize(&from, &mut to, None).map_err(|_| Unreadable::Damaged)?;
    RgbaImage::from_raw(w, h, to.into_vec()).ok_or(Unreadable::Damaged)
}

fn encode(i: &RgbaImage, quality: u8, exact: bool, color: &[u8]) -> Option<Vec<u8>> {
    let e = webp::Encoder::from_rgba(i, i.width(), i.height());
    let mut best = e.encode_simple(false, quality.into()).ok()?.to_vec();
    if exact {
        // Letters and flat colors often weigh less without losing anything, and look better...
        let same = e.encode_simple(true, 75.0).ok()?;
        if same.len() <= best.len() {
            best = same.to_vec();
        }
    }
    if color.is_empty() {
        return Some(best);
    }
    let alpha = i.pixels().any(|p| p[3] < 255);
    with_color(&best, i.width(), i.height(), alpha, color)
}

/// Puts a color profile in a WebP, which needs the extended form of the file.
fn with_color(plain: &[u8], w: u32, h: u32, alpha: bool, color: &[u8]) -> Option<Vec<u8>> {
    fn part(out: &mut Vec<u8>, name: &[u8; 4], data: &[u8]) -> Option<()> {
        out.extend_from_slice(name);
        out.extend_from_slice(&u32::try_from(data.len()).ok()?.to_le_bytes());
        out.extend_from_slice(data);
        if data.len() % 2 == 1 {
            out.push(0);
        }
        Some(())
    }
    let mut out = b"RIFF\0\0\0\0WEBP".to_vec();
    let mut head = vec![0x20 | if alpha { 0x10 } else { 0 }, 0, 0, 0];
    head.extend_from_slice(&(w - 1).to_le_bytes()[..3]);
    head.extend_from_slice(&(h - 1).to_le_bytes()[..3]);
    part(&mut out, b"VP8X", &head)?;
    part(&mut out, b"ICCP", color)?;
    // With alpha the plain file may be extended already, and only one header may stay...
    let mut rest = plain.get(12..)?;
    if rest.starts_with(b"VP8X") {
        rest = rest.get(18..)?;
    }
    out.extend_from_slice(rest);
    let size = u32::try_from(out.len() - 8).ok()?;
    out[4..8].copy_from_slice(&size.to_le_bytes());
    Some(out)
}

/// An `<img>` with its sizes. The browser downloads only the one that fits the screen.
///
/// ```
/// use stroma::images::Shown;
/// let sizes = [(320, "/gato/320.webp".to_owned()), (640, "/gato/640.webp".to_owned())];
/// let html = Shown { src: "/gato.jpg", alt: "Un gato", width: 2000, height: 1000, versions: &sizes, ..Shown::default() }.html();
/// assert!(html.into_string().contains(r#"srcset="/gato/320.webp 320w, /gato/640.webp 640w""#));
/// ```
#[derive(Debug, Clone, Copy, Default)]
pub struct Shown<'a> {
    /// The original, for a browser that does not understand the sizes.
    pub src: &'a str,
    /// What it shows, for who cannot see it. Empty when it is only an ornament.
    pub alt: &'a str,
    /// Of the original. With both, the text does not jump when the image arrives.
    pub width: u32,
    /// Of the original.
    pub height: u32,
    /// The width and the address of each size.
    pub versions: &'a [(u32, String)],
    /// How wide it looks on the page, such as `(min-width: 42rem) 39rem, 100vw`. Empty is the whole width of the screen.
    pub sizes: &'a str,
    /// Its class in your CSS.
    pub class: &'a str,
    /// It is the main image at the top of the page: it goes before the rest. The others wait until the person comes near.
    pub first: bool,
}

impl Shown<'_> {
    /// The tag.
    pub fn html(&self) -> Html {
        let set = self.versions.iter().map(|(w, at)| format!("{at} {w}w")).collect::<Vec<_>>().join(", ");
        let sizes = if self.sizes.is_empty() { "100vw" } else { self.sizes };
        let (varied, measured) = (!self.versions.is_empty(), self.width > 0 && self.height > 0);
        // `src` goes last, or some browsers start with the original...
        html! {
            img class=[(!self.class.is_empty()).then_some(self.class)]
                loading=[(!self.first).then_some("lazy")] fetchpriority=[self.first.then_some("high")]
                sizes=[varied.then_some(sizes)] srcset=[varied.then_some(set)]
                width=[measured.then_some(self.width)] height=[measured.then_some(self.height)]
                src=(self.src) alt=(self.alt);
        }
    }
}
