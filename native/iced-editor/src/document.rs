//! Non-destructive, integer-pixel editor. The original is immutable, even across undo,
//! rendering, and background exports. All edit geometry is half-open and source-relative.
use crate::annotation::{AnnotationKind, Cap, Geometry, Layer, LayerId, Style};
use std::fs::{self, File, OpenOptions};
use std::io::{self, BufRead, BufReader, BufWriter, Cursor, Read, Seek, SeekFrom, Write};
use std::path::Path;
use std::sync::Arc;

// Same admission limits as Capture's existing Qt/Cairo document loader.
const MAX_DIM: u32 = 16_384;
const MAX_PIXELS: u64 = 64 * 1024 * 1024;
const MAX_INPUT_BYTES: u64 = 400_000_000;
const REDACT: [u8; 4] = [17, 17, 17, 255];

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct PixelRect {
    pub x: u32,
    pub y: u32,
    pub width: u32,
    pub height: u32,
}

impl PixelRect {
    pub fn intersection(self, other: Self) -> Option<Self> {
        let x = self.x.max(other.x);
        let y = self.y.max(other.y);
        let right = self
            .x
            .saturating_add(self.width)
            .min(other.x.saturating_add(other.width));
        let bottom = self
            .y
            .saturating_add(self.height)
            .min(other.y.saturating_add(other.height));
        (right > x && bottom > y).then(|| Self {
            x,
            y,
            width: right - x,
            height: bottom - y,
        })
    }

    /// Map both drag directions to the touched physical pixels. Caller supplies image-space
    /// coordinates, not logical window coordinates. Clip before rounding to avoid a band
    /// at the edges when the entire gesture is outside the picture.
    pub fn from_drag(start: (f64, f64), end: (f64, f64), bounds: Self) -> Option<Self> {
        let (sx, sy) = start;
        let (ex, ey) = end;
        if ![sx, sy, ex, ey].iter().all(|v| v.is_finite()) {
            return None;
        }
        let l = sx.min(ex).max(bounds.x as f64);
        let t = sy.min(ey).max(bounds.y as f64);
        let r = sx.max(ex).min(bounds.x.saturating_add(bounds.width) as f64);
        let b = sy
            .max(ey)
            .min(bounds.y.saturating_add(bounds.height) as f64);
        if l >= r || t >= b {
            return None;
        }
        let x = l.floor() as u32;
        let y = t.floor() as u32;
        Some(Self {
            x,
            y,
            width: r.ceil() as u32 - x,
            height: b.ceil() as u32 - y,
        })
    }
}

#[derive(Clone)]
struct EditState {
    crop: PixelRect,
    layers: Arc<Vec<Arc<Layer>>>,
}

/// Shared immutable source and bounded metadata snapshots. Strokes and text are
/// themselves shared by Arc; undo never copies source or prior stroke data.
#[derive(Clone)]
pub struct Document {
    width: u32,
    height: u32,
    source: Arc<Vec<u8>>,
    opaque: bool,
    edits: Vec<EditState>,
    head: usize,
    next_id: LayerId,
    revision: u64,
}

// An event/debug log must never dump the user's screenshot or giant pixel buffers.
impl std::fmt::Debug for Document {
    fn fmt(&self, out: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        out.debug_struct("Document")
            .field("width", &self.width)
            .field("height", &self.height)
            .field("edits", &self.edits.len())
            .field("head", &self.head)
            .finish_non_exhaustive()
    }
}

fn rgba_len(w: u32, h: u32) -> Result<usize, String> {
    if !(1..=MAX_DIM).contains(&w)
        || !(1..=MAX_DIM).contains(&h)
        || u64::from(w) * u64::from(h) > MAX_PIXELS
    {
        return Err("Screenshot dimensions exceed limits".into());
    }
    Ok((w as usize) * (h as usize) * 4)
}

fn buffer(n: usize) -> Result<Vec<u8>, String> {
    let mut v = Vec::new();
    v.try_reserve_exact(n)
        .map_err(|_| "Not enough memory for this screenshot".to_owned())?;
    v.resize(n, 0);
    Ok(v)
}

/// Cairo's source surfaces use premultiplied components; a PNG round trip does not
/// preserve invisible RGB or every straight value at low alpha. Canonicalizing once
/// keeps the preview, clipboard and exported pixels identical to the reference.
fn canonicalize_rgba(rgba: &mut [u8]) -> bool {
    let mut opaque = true;
    for px in rgba.chunks_exact_mut(4) {
        let a = u32::from(px[3]);
        opaque &= a == 255;
        match a {
            255 => {}
            0 => px[..3].fill(0),
            _ => {
                for ch in &mut px[..3] {
                    let premul = (u32::from(*ch) * a + 127) / 255;
                    *ch = ((premul * 255 + a / 2) / a) as u8;
                }
            }
        }
    }
    opaque
}

// Limit all reads, including seeks, to the size seen on the opened file descriptor.
// A file that grows during decoding cannot exceed the admitted byte budget.
struct LimitedFile {
    file: File,
    len: u64,
    pos: u64,
}
impl Read for LimitedFile {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        let count = self.len.saturating_sub(self.pos).min(buf.len() as u64) as usize;
        let n = self.file.read(&mut buf[..count])?;
        self.pos += n as u64;
        Ok(n)
    }
}
impl Seek for LimitedFile {
    fn seek(&mut self, from: SeekFrom) -> io::Result<u64> {
        let n = match from {
            SeekFrom::Start(n) => i128::from(n),
            SeekFrom::Current(n) => i128::from(self.pos) + i128::from(n),
            SeekFrom::End(n) => i128::from(self.len) + i128::from(n),
        };
        if n < 0 || n > i128::from(self.len) {
            return Err(io::Error::other("Seek outside screenshot file"));
        }
        self.pos = self.file.seek(SeekFrom::Start(n as u64))?;
        Ok(self.pos)
    }
}

impl Document {
    pub fn from_rgba(width: u32, height: u32, mut rgba: Vec<u8>) -> Result<Self, String> {
        if rgba.len() != rgba_len(width, height)? {
            return Err("Invalid screenshot pixel buffer".into());
        }
        let opaque = canonicalize_rgba(&mut rgba);
        Ok(Self {
            width,
            height,
            source: Arc::new(rgba),
            opaque,
            edits: vec![EditState {
                crop: PixelRect {
                    x: 0,
                    y: 0,
                    width,
                    height,
                },
                layers: Arc::new(Vec::new()),
            }],
            head: 0,
            next_id: 1,
            revision: 0,
        })
    }

    pub fn open_png(path: &Path) -> Result<Self, String> {
        const INVALID: &str = "Choose a regular PNG file, not a link, folder or device";
        if !fs::symlink_metadata(path)
            .map_err(|e| e.to_string())?
            .is_file()
        {
            return Err(INVALID.into());
        }
        let mut options = OpenOptions::new();
        options.read(true);
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt;
            options.custom_flags(libc::O_NONBLOCK | libc::O_NOFOLLOW);
        }
        #[cfg(windows)]
        {
            use std::os::windows::fs::OpenOptionsExt;
            options.custom_flags(0x0020_0000); // FILE_FLAG_OPEN_REPARSE_POINT
        }
        let file = options.open(path).map_err(|e| e.to_string())?;
        let meta = file.metadata().map_err(|e| e.to_string())?;
        #[cfg(windows)]
        {
            use std::os::windows::fs::MetadataExt;
            if meta.file_attributes() & 0x400 != 0 {
                return Err(INVALID.into());
            }
        }
        if !meta.is_file() || !(1..=MAX_INPUT_BYTES).contains(&meta.len()) {
            return Err("Invalid or excessively large PNG file".into());
        }
        Self::decode(BufReader::new(LimitedFile {
            file,
            len: meta.len(),
            pos: 0,
        }))
    }

    pub fn from_png_bytes(bytes: &[u8]) -> Result<Self, String> {
        if !(1..=MAX_INPUT_BYTES).contains(&(bytes.len() as u64)) {
            return Err("Invalid or excessively large PNG file".into());
        }
        Self::decode(Cursor::new(bytes))
    }

    fn decode<R: BufRead + Seek>(input: R) -> Result<Self, String> {
        let mut options = png::DecodeOptions::default();
        options.set_ignore_checksums(false);
        options.set_skip_ancillary_crc_failures(false);
        options.set_ignore_text_chunk(true);
        options.set_ignore_iccp_chunk(true);
        let mut decoder = png::Decoder::new_with_options(input, options);
        decoder.set_limits(png::Limits {
            bytes: 64 * 1024 * 1024,
        });
        decoder.set_transformations(png::Transformations::EXPAND);
        let head = decoder
            .read_header_info()
            .map_err(|e| format!("Invalid PNG: {e}"))?;
        let (w, h) = (head.width, head.height);
        let stride_len = rgba_len(w, h)?;
        let mut decoder = decoder
            .read_info()
            .map_err(|e| format!("Invalid PNG: {e}"))?;
        if decoder.info().animation_control.is_some() || decoder.info().frame_control.is_some() {
            return Err("Open a still PNG screenshot, not an animation".into());
        }
        let n = decoder
            .output_buffer_size()
            .filter(|n| *n <= stride_len * 2)
            .ok_or("Invalid screenshot pixel buffer")?;
        // Decode into the final allocation. Expand grayscale/RGB backwards in place,
        // including interlaced input; do not keep a second decoded copy.
        let mut rgba = buffer(n.max(stride_len))?;
        let frame = decoder
            .next_frame(&mut rgba[..n])
            .map_err(|e| format!("Invalid PNG: {e}"))?;
        decoder
            .finish()
            .map_err(|e| format!("Incomplete PNG: {e}"))?;
        if (frame.width, frame.height) != (w, h) || frame.buffer_size() != n {
            return Err("Invalid screenshot frame".into());
        }
        let channels = match frame.color_type {
            png::ColorType::Rgba => 4,
            png::ColorType::Rgb => 3,
            png::ColorType::GrayscaleAlpha => 2,
            png::ColorType::Grayscale => 1,
            png::ColorType::Indexed => return Err("Unsupported PNG palette".into()),
        };
        if frame.bit_depth == png::BitDepth::Sixteen {
            // Cairo 1.18 reads high-depth sources into a float surface. Reducing the
            // *unassociated* 16-bit samples too early loses visible low-alpha detail.
            let input_stride = channels * 2;
            let mut convert = |i: usize| {
                let offset = i * input_stride;
                let sample =
                    |c: usize| u16::from_be_bytes([rgba[offset + 2 * c], rgba[offset + 2 * c + 1]]);
                let v = sample(0);
                let (r, g, b, a) = match channels {
                    1 => (v, v, v, u16::MAX),
                    2 => (v, v, v, sample(1)),
                    3 => (v, sample(1), sample(2), u16::MAX),
                    _ => (v, sample(1), sample(2), sample(3)),
                };
                let alpha = f32::from(a) / 65535.0;
                let a8 = (alpha * 256.0) as u8;
                let channel = |c| {
                    if a8 == 0 {
                        return 0;
                    }
                    let pm = ((f32::from(c) / 65535.0 * alpha) * 256.0) as u8;
                    ((u32::from(pm) * 255 + u32::from(a8) / 2) / u32::from(a8)) as u8
                };
                let out = [channel(r), channel(g), channel(b), a8];
                rgba[i * 4..i * 4 + 4].copy_from_slice(&out);
            };
            if input_stride < 4 {
                (0..n / input_stride).rev().for_each(&mut convert);
            } else {
                (0..n / input_stride).for_each(&mut convert);
            }
            rgba.truncate(stride_len);
            rgba.shrink_to_fit();
            // The quantized straight values are already canonical; from_rgba is idempotent.
        } else if frame.bit_depth != png::BitDepth::Eight {
            return Err("Unsupported screenshot bit depth".into());
        } else if channels != 4 {
            for i in (0..n / channels).rev() {
                let p = i * channels;
                let g = rgba[p];
                let px = match channels {
                    1 => [g, g, g, 255],
                    2 => [g, g, g, rgba[p + 1]],
                    _ => [g, rgba[p + 1], rgba[p + 2], 255],
                };
                rgba[i * 4..i * 4 + 4].copy_from_slice(&px);
            }
        }
        Self::from_rgba(w, h, rgba)
    }

    pub fn original_size(&self) -> (u32, u32) {
        (self.width, self.height)
    }
    pub fn original_rgba(&self) -> Arc<Vec<u8>> {
        Arc::clone(&self.source)
    }
    pub fn crop_bounds(&self) -> PixelRect {
        self.edits[self.head].crop
    }
    pub fn visual_revision(&self) -> u64 {
        self.revision
    }
    pub fn layers(&self) -> &[Arc<Layer>] {
        &self.edits[self.head].layers
    }
    pub fn layer(&self, id: LayerId) -> Option<&Layer> {
        self.layers().iter().find(|l| l.id == id).map(Arc::as_ref)
    }
    pub fn redactions(&self) -> impl Iterator<Item = PixelRect> + '_ {
        self.layers().iter().filter_map(|l| {
            if l.visible && l.kind == AnnotationKind::Redact {
                if let Geometry::Box(r) = l.geometry {
                    Some(r)
                } else {
                    None
                }
            } else {
                None
            }
        })
    }
    fn full(&self) -> PixelRect {
        PixelRect {
            x: 0,
            y: 0,
            width: self.width,
            height: self.height,
        }
    }
    fn push(&mut self, state: EditState) -> bool {
        self.edits.truncate(self.head + 1);
        self.edits.push(state);
        if self.edits.len() > 129 {
            self.edits.remove(0);
        }
        self.head = self.edits.len() - 1;
        self.revision = self.revision.wrapping_add(1);
        true
    }
    fn set_layers(&mut self, layers: Vec<Arc<Layer>>) -> bool {
        self.push(EditState {
            crop: self.crop_bounds(),
            layers: Arc::new(layers),
        })
    }
    pub fn set_crop(&mut self, rect: PixelRect) -> bool {
        let Some(r) = self.full().intersection(rect) else {
            return false;
        };
        if r == self.crop_bounds() {
            return false;
        }
        self.push(EditState {
            crop: r,
            layers: self.edits[self.head].layers.clone(),
        })
    }
    pub fn crop(&mut self, rect: PixelRect) -> bool {
        self.crop_bounds()
            .intersection(rect)
            .is_some_and(|r| self.set_crop(r))
    }
    pub fn redact(&mut self, rect: PixelRect) -> bool {
        self.crop_bounds().intersection(rect).is_some_and(|r| {
            self.add_layer(AnnotationKind::Redact, Geometry::Box(r), Style::default())
                .is_ok()
        })
    }
    fn normalize_geometry(&self, kind: AnnotationKind, geometry: Geometry) -> Option<Geometry> {
        if !geometry.valid(kind) {
            return None;
        }
        match geometry {
            Geometry::Box(r) => self.full().intersection(r).map(Geometry::Box),
            Geometry::Path(mut p) => {
                for (x, y) in &mut p {
                    *x = x.clamp(0., self.width as f32);
                    *y = y.clamp(0., self.height as f32);
                }
                let g = Geometry::Path(p);
                g.valid(kind).then_some(g)
            }
            Geometry::Text {
                position: (x, y),
                value,
            } => Some(Geometry::Text {
                position: (
                    x.clamp(0., self.width.saturating_sub(1) as f32),
                    y.clamp(0., self.height.saturating_sub(1) as f32),
                ),
                value,
            }),
            Geometry::Step {
                position: (x, y),
                number,
            } => Some(Geometry::Step {
                position: (
                    x.clamp(0., self.width.saturating_sub(1) as f32),
                    y.clamp(0., self.height.saturating_sub(1) as f32),
                ),
                number,
            }),
        }
    }
    fn point_budget(&self, exclude: Option<LayerId>, geometry: &Geometry) -> bool {
        let count = |g: &Geometry| match g {
            Geometry::Path(p) => p.len(),
            _ => 0,
        };
        let existing: usize = self
            .layers()
            .iter()
            .filter(|l| Some(l.id) != exclude)
            .map(|l| count(&l.geometry))
            .sum();
        existing.saturating_add(count(geometry)) <= 100_000
    }
    pub fn add_layer(
        &mut self,
        kind: AnnotationKind,
        geometry: Geometry,
        mut style: Style,
    ) -> Result<LayerId, String> {
        if self.layers().len() >= 2000 {
            return Err("Too many layers".into());
        }
        if !style.valid() {
            return Err("Invalid annotation style".into());
        }
        if !self.point_budget(None, &geometry) {
            return Err("Too many drawing points".into());
        }
        let mut geometry = self
            .normalize_geometry(kind, geometry)
            .ok_or("Invalid layer geometry")?;
        if let Geometry::Step { number, .. } = &mut geometry {
            if *number == 0 {
                *number = self
                    .layers()
                    .iter()
                    .filter_map(|l| {
                        if let Geometry::Step { number, .. } = l.geometry {
                            Some(number)
                        } else {
                            None
                        }
                    })
                    .max()
                    .unwrap_or(0)
                    + 1;
            }
            if *number > 999 {
                return Err("Too many step markers".into());
            }
        }
        if kind == AnnotationKind::Arrow && style.end == Cap::None {
            style.end = Cap::Arrow;
        }
        let id = self.next_id;
        self.next_id = self
            .next_id
            .checked_add(1)
            .ok_or("Layer ID limit exceeded")?;
        let mut layers = self.layers().to_vec();
        layers.push(Arc::new(Layer {
            id,
            kind,
            name: String::new(),
            visible: true,
            locked: false,
            style,
            geometry,
        }));
        self.set_layers(layers);
        Ok(id)
    }
    fn change_layer(
        &mut self,
        id: LayerId,
        allow_locked: bool,
        change: impl FnOnce(&mut Layer),
    ) -> bool {
        let Some(index) = self.layers().iter().position(|l| l.id == id) else {
            return false;
        };
        let old = &self.layers()[index];
        if old.locked && !allow_locked {
            return false;
        }
        let mut new = (**old).clone();
        change(&mut new);
        if new == **old {
            return false;
        }
        let mut layers = self.layers().to_vec();
        layers[index] = Arc::new(new);
        self.set_layers(layers)
    }
    pub fn set_layer_name(&mut self, id: LayerId, name: &str) -> bool {
        if name.contains('\0') {
            return false;
        }
        let name = name.trim().chars().take(64).collect();
        self.change_layer(id, true, |l| l.name = name)
    }
    pub fn set_layer_visible(&mut self, id: LayerId, value: bool) -> bool {
        self.change_layer(id, true, |l| l.visible = value)
    }
    pub fn set_layer_locked(&mut self, id: LayerId, value: bool) -> bool {
        self.change_layer(id, true, |l| l.locked = value)
    }
    pub fn set_layer_style(&mut self, id: LayerId, style: Style) -> bool {
        if !style.valid() {
            return false;
        }
        self.change_layer(id, false, |l| l.style = style)
    }
    pub fn set_layer_geometry(&mut self, id: LayerId, g: Geometry) -> bool {
        if !self.point_budget(Some(id), &g) {
            return false;
        }
        let Some(layer) = self.layer(id) else {
            return false;
        };
        let Some(g) = self.normalize_geometry(layer.kind, g) else {
            return false;
        };
        if matches!(g, Geometry::Step { number: 0, .. }) {
            return false;
        }
        self.change_layer(id, false, |l| l.geometry = g)
    }
    pub fn move_layer(&mut self, id: LayerId, index: usize) -> bool {
        let Some(from) = self.layers().iter().position(|l| l.id == id && !l.locked) else {
            return false;
        };
        let to = index.min(self.layers().len() - 1);
        if from == to {
            return false;
        }
        let mut layers = self.layers().to_vec();
        let l = layers.remove(from);
        layers.insert(to, l);
        self.set_layers(layers)
    }
    pub fn delete_layer(&mut self, id: LayerId) -> bool {
        let Some(from) = self.layers().iter().position(|l| l.id == id && !l.locked) else {
            return false;
        };
        let mut layers = self.layers().to_vec();
        layers.remove(from);
        self.set_layers(layers)
    }
    pub fn hit_layer(&self, position: (f32, f32)) -> Option<LayerId> {
        self.layers()
            .iter()
            .rev()
            .find(|l| l.visible && !l.locked && l.hit(position))
            .map(|l| l.id)
    }
    pub fn can_undo(&self) -> bool {
        self.head > 0
    }
    pub fn can_redo(&self) -> bool {
        self.head + 1 < self.edits.len()
    }
    pub fn undo(&mut self) -> bool {
        if !self.can_undo() {
            return false;
        }
        self.head -= 1;
        self.revision = self.revision.wrapping_add(1);
        true
    }
    pub fn redo(&mut self) -> bool {
        if !self.can_redo() {
            return false;
        }
        self.head += 1;
        self.revision = self.revision.wrapping_add(1);
        true
    }
    pub fn render_preview(&self, width: u32, height: u32) -> Result<Vec<u8>, String> {
        self.render_region_preview(self.full(), width, height)
    }
    pub fn render_region_preview(
        &self,
        region: PixelRect,
        width: u32,
        height: u32,
    ) -> Result<Vec<u8>, String> {
        rgba_len(width, height)?;
        if self.full().intersection(region) != Some(region) {
            return Err("Invalid preview bounds".into());
        }
        crate::composite::render(
            &self.source,
            self.width,
            self.height,
            region,
            width,
            height,
            self.layers(),
        )
    }
    /// Only run for export. Rows without edits borrow the original allocation. A row
    /// crossing redactions uses a single reusable scratch row, regardless of history.
    fn paint_rows(&self, mut write: impl FnMut(&[u8]) -> io::Result<()>) -> io::Result<()> {
        let crop = self.crop_bounds();
        if self
            .layers()
            .iter()
            .any(|l| l.visible && l.kind != AnnotationKind::Redact)
        {
            let pixels = self
                .render_region_preview(crop, crop.width, crop.height)
                .map_err(io::Error::other)?;
            for row in pixels.chunks_exact(crop.width as usize * 4) {
                write(row)?;
            }
            return Ok(());
        }
        let redactions: Vec<_> = self
            .redactions()
            .filter_map(|r| r.intersection(crop))
            .collect();
        let stride = crop.width as usize * 4;
        let mut scratch = Vec::new();
        for y in crop.y..crop.y + crop.height {
            let start = ((y as usize) * self.width as usize + crop.x as usize) * 4;
            let original = &self.source[start..start + stride];
            let mut active = redactions
                .iter()
                .filter(|r| r.y <= y && y < r.y + r.height)
                .peekable();
            if active.peek().is_none() {
                write(original)?;
                continue;
            }
            scratch.clear();
            scratch.extend_from_slice(original);
            for r in active {
                let left = (r.x - crop.x) as usize * 4;
                let right = left + r.width as usize * 4;
                for px in scratch[left..right].chunks_exact_mut(4) {
                    px.copy_from_slice(&REDACT);
                }
            }
            write(&scratch)?;
        }
        Ok(())
    }
    pub fn render_rgba(&self) -> Result<(u32, u32, Vec<u8>), String> {
        let r = self.crop_bounds();
        if self
            .layers()
            .iter()
            .any(|l| l.visible && l.kind != AnnotationKind::Redact)
        {
            return Ok((
                r.width,
                r.height,
                self.render_region_preview(r, r.width, r.height)?,
            ));
        }
        let mut pixels = Vec::new();
        pixels
            .try_reserve_exact(rgba_len(r.width, r.height)?)
            .map_err(|_| "Not enough memory to render screenshot".to_owned())?;
        self.paint_rows(|row| {
            pixels.extend_from_slice(row);
            Ok(())
        })
        .map_err(|e| e.to_string())?;
        Ok((r.width, r.height, pixels))
    }
    fn write_png<W: Write>(&self, sink: W) -> Result<(), String> {
        let crop = self.crop_bounds();
        let mut enc = png::Encoder::new(sink, crop.width, crop.height);
        // Match the reference encoder's size/quality policy. Fast/RGBA encoding
        // makes typical opaque desktop screenshots up to four times as large.
        enc.set_color(if self.opaque {
            png::ColorType::Rgb
        } else {
            png::ColorType::Rgba
        });
        enc.set_depth(png::BitDepth::Eight);
        enc.set_deflate_compression(png::DeflateCompression::Level(4));
        enc.set_filter(png::Filter::Adaptive);
        let mut writer = enc.write_header().map_err(|e| e.to_string())?;
        let mut stream = writer
            .stream_writer_with_size(64 * 1024)
            .map_err(|e| e.to_string())?;
        if self.opaque {
            let mut row_rgb = buffer(crop.width as usize * 3)?;
            self.paint_rows(|row| {
                for (src, dst) in row.chunks_exact(4).zip(row_rgb.chunks_exact_mut(3)) {
                    dst.copy_from_slice(&src[..3]);
                }
                stream.write_all(&row_rgb)
            })
            .map_err(|e| e.to_string())?;
        } else {
            self.paint_rows(|row| stream.write_all(row))
                .map_err(|e| e.to_string())?;
        }
        stream.finish().map_err(|e| e.to_string())?;
        writer.finish().map_err(|e| e.to_string())
    }
    pub fn encode_png(&self) -> Result<Vec<u8>, String> {
        let mut bytes = Vec::new();
        self.write_png(&mut bytes)?;
        Ok(bytes)
    }

    /// Publish only a fully encoded PNG. Never replace an existing file or link,
    /// including one created while encoding. Export carries no private source metadata.
    pub fn save_png_no_overwrite(&self, path: &Path) -> Result<(), String> {
        save_new(path, |out| self.write_png(out))
    }
}

fn save_new(
    path: &Path,
    write: impl FnOnce(&mut dyn Write) -> Result<(), String>,
) -> Result<(), String> {
    let parent = path
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or_else(|| Path::new("."));
    if path.file_name().is_none() {
        return Err("Choose a PNG file name".into());
    }
    let exists = || "Destination already exists; choose a different name".to_owned();
    // Avoid a pointless encode on the common collision; persist_noclobber, not this
    // check, is the actual no-replace guarantee against concurrent writers.
    match fs::symlink_metadata(path) {
        Ok(_) => return Err(exists()),
        Err(ref e) if e.kind() == io::ErrorKind::NotFound => {}
        Err(e) => return Err(e.to_string()),
    }
    // Stage in the *destination directory*, with a private file mode and random name.
    let mut tmp = tempfile::Builder::new()
        .prefix(".pentad-capture-")
        .suffix(".part")
        .tempfile_in(parent)
        .map_err(|e| e.to_string())?;
    let result = (|| {
        let mut out = BufWriter::new(tmp.as_file_mut());
        write(&mut out)?;
        out.flush().map_err(|e| e.to_string())?;
        out.get_ref().sync_all().map_err(|e| e.to_string())
    })();
    if let Err(error) = result {
        return Err(close_after_error(tmp, error));
    }
    match tmp.persist_noclobber(path) {
        Ok(_) => Ok(()),
        Err(e) => {
            let message = if e.error.kind() == io::ErrorKind::AlreadyExists {
                exists()
            } else {
                format!("Cannot publish PNG without overwriting: {}", e.error)
            };
            Err(close_after_error(e.file, message))
        }
    }
}

fn close_after_error(tmp: tempfile::NamedTempFile, error: String) -> String {
    match tmp.close() {
        Ok(()) => error,
        Err(cleanup) => format!("{error} (temporary file cleanup failed: {cleanup})"),
    }
}

#[cfg(test)]
mod publication_failure_tests {
    use super::*;

    #[test]
    fn failed_encoder_does_not_expose_partial_pixels_or_leave_stage() {
        let dir = tempfile::tempdir().unwrap();
        let out = dir.path().join("output.png");
        let err = save_new(&out, |stream| {
            stream.write_all(b"partial image").unwrap();
            Err("simulated encoder error".into())
        })
        .unwrap_err();
        assert!(err.contains("encoder error"));
        assert_eq!(fs::read_dir(dir.path()).unwrap().count(), 0);
    }

    #[test]
    fn destination_created_during_encoding_is_not_overwritten() {
        let dir = tempfile::tempdir().unwrap();
        let out = dir.path().join("output.png");
        let err = save_new(&out, |stream| {
            fs::write(&out, b"another writer").unwrap();
            stream.write_all(b"finished output").unwrap();
            Ok(())
        })
        .unwrap_err();
        assert!(err.contains("exists"));
        assert_eq!(fs::read(&out).unwrap(), b"another writer");
        assert_eq!(fs::read_dir(dir.path()).unwrap().count(), 1);
    }
}
