//! Offline batch image resize core. The trusted platform adapter must resolve and
//! authorize selected source paths and output directory before invoking this module.
//! No Tauri command or public path capability is registered by this candidate.
use image::{DynamicImage, ImageDecoder, ImageFormat, ImageReader, Limits};
use image::codecs::{png::PngDecoder, webp::WebPDecoder};
use image::imageops::{self, FilterType};
use std::{
    fmt, fs::{self, File}, io::{self, BufReader, BufWriter, Write},
    path::{Path, PathBuf}, sync::atomic::{AtomicBool, Ordering},
};
use tempfile::NamedTempFile;

// Initial conservative limits: existing engine resource budget can supply stricter
// values later. Individual codec scratch allocation is best-effort, not a sandbox.
const MAX_DIM: u32 = 16_384;
const MAX_PIXELS: u64 = 16_000_000;
const MAX_SOURCE_BYTES: u64 = 128 * 1024 * 1024;
const MAX_FILES: usize = 2_048;
const MAX_DECODER_ALLOC: u64 = 192 * 1024 * 1024;
const MAX_WORKING_BYTES: u64 = 384 * 1024 * 1024;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SizeMode {
    Percent(u32), Width(u32), Height(u32), Longest(u32),
    Box { width: u32, height: u32 },
}
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ResizeOptions {
    pub mode: SizeMode,
    pub keep_aspect: bool,
    pub allow_upscale: bool,
}
impl Default for ResizeOptions {
    fn default() -> Self { Self { mode: SizeMode::Percent(50), keep_aspect: true, allow_upscale: false } }
}

#[derive(Debug)]
pub enum ResizeError {
    Invalid(&'static str),
    Unsupported(&'static str),
    Conflict(PathBuf),
    Cancelled,
    Io(io::Error),
    Codec(image::ImageError),
}
impl fmt::Display for ResizeError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Invalid(s) | Self::Unsupported(s) => f.write_str(s),
            Self::Conflict(p) => write!(f, "Destination already exists: {}", p.display()),
            Self::Cancelled => f.write_str("Cancelled before output was committed"),
            Self::Io(e) => write!(f, "File error: {e}"),
            Self::Codec(e) => write!(f, "Image error: {e}"),
        }
    }
}
impl std::error::Error for ResizeError {}
impl From<io::Error> for ResizeError { fn from(e: io::Error) -> Self { Self::Io(e) } }
impl From<image::ImageError> for ResizeError { fn from(e: image::ImageError) -> Self { Self::Codec(e) } }

type Result<T> = std::result::Result<T, ResizeError>;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ResizePlan {
    /// Original displayed dimensions AFTER EXIF orientation.
    pub original: (u32, u32),
    pub target: (u32, u32),
    pub destination: PathBuf,
    /// Concrete output format; BMP with alpha becomes PNG to avoid losing alpha.
    pub format: ImageFormat,
    pub warnings: Vec<&'static str>,
}
#[derive(Debug)]
pub enum FileState { Saved(ResizePlan), Skipped(ResizeError), Failed(ResizeError), Cancelled }
#[derive(Debug)]
pub struct FileOutcome { pub source: PathBuf, pub state: FileState }

pub trait ResizeCancellation { fn is_cancelled(&self) -> bool; }
impl ResizeCancellation for AtomicBool {
    fn is_cancelled(&self) -> bool { self.load(Ordering::Acquire) }
}
fn cancelled(cancel: &impl ResizeCancellation) -> Result<()> {
    if cancel.is_cancelled() { Err(ResizeError::Cancelled) } else { Ok(()) }
}
fn dimensions_ok(w: u32, h: u32) -> Result<()> {
    if w == 0 || h == 0 || w > MAX_DIM || h > MAX_DIM || u64::from(w) * u64::from(h) > MAX_PIXELS {
        Err(ResizeError::Invalid("Image dimensions exceed the resize resource limit"))
    } else { Ok(()) }
}
fn rounded_scaled(n: u32, numerator: u32, denominator: u32) -> Result<u32> {
    if numerator == 0 || denominator == 0 { return Err(ResizeError::Invalid("Resize value must be positive")); }
    let scaled = ((u64::from(n) * u64::from(numerator) + u64::from(denominator) / 2) / u64::from(denominator)).max(1);
    u32::try_from(scaled).map_err(|_| ResizeError::Invalid("Target dimension is too large"))
}
/// Pure sizing logic, used by both preview and execution. Ratio rounding within
/// one pixel; no implicit enlargement. Unlocked proportions apply only to Box.
pub fn target_dimensions(original: (u32, u32), options: ResizeOptions) -> Result<(u32, u32)> {
    let (w, h) = original;
    dimensions_ok(w, h)?;
    let (num, den) = match options.mode {
        SizeMode::Percent(p) => (p, 100),
        SizeMode::Width(v) => (v, w),
        SizeMode::Height(v) => (v, h),
        SizeMode::Longest(v) => (v, w.max(h)),
        SizeMode::Box { width, height } if !options.keep_aspect => {
            if width == 0 || height == 0 { return Err(ResizeError::Invalid("Resize value must be positive")); }
            let target = if options.allow_upscale { (width, height) } else { (width.min(w), height.min(h)) };
            dimensions_ok(target.0, target.1)?;
            resize_memory_ok(original, target)?;
            return Ok(target);
        }
        SizeMode::Box { width, height } => {
            if width == 0 || height == 0 { return Err(ResizeError::Invalid("Resize value must be positive")); }
            if u64::from(width) * u64::from(h) <= u64::from(height) * u64::from(w) { (width, w) } else { (height, h) }
        }
    };
    if num == 0 { return Err(ResizeError::Invalid("Resize value must be positive")); }
    let num = if options.allow_upscale { num } else { num.min(den) };
    let result = (rounded_scaled(w, num, den)?, rounded_scaled(h, num, den)?);
    dimensions_ok(result.0, result.1)?;
    resize_memory_ok(original, result)?;
    Ok(result)
}
/// image 0.25.10's Lanczos3 first builds a Rgba32FImage of source_width * target_height.
/// Pixel caps on input/output alone cannot bound that intermediate for extreme unlocked
/// aspect changes. Budget source copies, intermediate, output copies, and filter scratch
/// before passing dimensions to any resize routine. Actual codec limits are separate.
fn resize_memory_ok(original: (u32,u32), target: (u32,u32)) -> Result<()> {
    if original == target { return Ok(()); }
    let source = u64::from(original.0) * u64::from(original.1);
    let intermediate = u64::from(original.0) * u64::from(target.1);
    let output = u64::from(target.0) * u64::from(target.1);
    // Inputs already passed dimension bounds; all products and sum fit u64.
    let working = source * 12 + intermediate * 16 + output * 8 + 16 * 1024 * 1024;
    if working > MAX_WORKING_BYTES {
        return Err(ResizeError::Invalid("Resize would exceed the working-memory budget"));
    }
    Ok(())
}
fn decoder_limits() -> Limits {
    let mut limits = Limits::default();
    limits.max_image_width = Some(MAX_DIM);
    limits.max_image_height = Some(MAX_DIM);
    limits.max_alloc = Some(MAX_DECODER_ALLOC);
    limits
}
fn real_directory(path: &Path) -> Result<PathBuf> {
    if fs::symlink_metadata(path)?.file_type().is_symlink() || !fs::metadata(path)?.is_dir() {
        return Err(ResizeError::Invalid("Output must be an existing real directory"));
    }
    Ok(fs::canonicalize(path)?)
}
fn source_reader(path: &Path) -> Result<ImageReader<BufReader<File>>> {
    let info = fs::symlink_metadata(path)?;
    if !info.file_type().is_file() || info.len() > MAX_SOURCE_BYTES {
        return Err(ResizeError::Invalid("Input must be a regular, bounded image file; links are not followed"));
    }
    let file = File::open(path)?;
    let opened = file.metadata()?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        if (info.dev(), info.ino()) != (opened.dev(), opened.ino()) {
            return Err(ResizeError::Invalid("Input identity changed while opening"));
        }
    }
    if !opened.is_file() || opened.len() > MAX_SOURCE_BYTES {
        return Err(ResizeError::Invalid("Input changed or exceeds resource limit"));
    }
    let mut reader = ImageReader::new(BufReader::new(file)).with_guessed_format()?;
    reader.limits(decoder_limits());
    Ok(reader)
}
fn supported_format(format: Option<ImageFormat>) -> Result<ImageFormat> {
    match format {
        Some(f @ (ImageFormat::Png | ImageFormat::Jpeg | ImageFormat::WebP | ImageFormat::Bmp)) => Ok(f),
        _ => Err(ResizeError::Unsupported("Only JPEG, static PNG, static WebP and BMP are supported; no animation or multipage conversion")),
    }
}
/// Decode with actual format detection, codec-level limits and EXIF normalization.
/// APNG/animated WebP are explicitly rejected before reducing to a single frame.
fn decoded(path: &Path) -> Result<(DynamicImage, ImageFormat, Vec<&'static str>)> {
    let reader = source_reader(path)?;
    let format = supported_format(reader.format())?;
    let (pixels, warnings) = match format {
        ImageFormat::Png => {
            let d = PngDecoder::with_limits(reader.into_inner(), decoder_limits())?;
            if d.is_apng()? { return Err(ResizeError::Unsupported("Animated PNG would lose frames")); }
            decode_with(d)?
        }
        ImageFormat::WebP => {
            let d = WebPDecoder::new(reader.into_inner())?;
            if d.has_animation() { return Err(ResizeError::Unsupported("Animated WebP would lose frames")); }
            decode_with(d)?
        }
        _ => decode_with(reader.into_decoder()?)?,
    };
    Ok((pixels, format, warnings))
}
pub(crate) fn decode_with(mut decoder: impl ImageDecoder) -> Result<(DynamicImage, Vec<&'static str>)> {
    let (w, h) = decoder.dimensions();
    dimensions_ok(w, h)?;
    decoder.set_limits(decoder_limits())?;
    // Do not silently convert high-depth images to 8 bits in this first engine.
    use image::ColorType::*;
    if !matches!(decoder.color_type(), L8 | La8 | Rgb8 | Rgba8) {
        return Err(ResizeError::Unsupported("High-bit-depth image would lose precision; skipped"));
    }
    let orientation = decoder.orientation()?;
    let mut warnings = vec!["The new copy omits source metadata; original is unchanged"];
    if decoder.icc_profile()?.is_some() {
        warnings.push("Embedded colour profile is not copied; colour equivalence is not guaranteed");
    }
    let mut pixels = DynamicImage::from_decoder(decoder)?;
    pixels.apply_orientation(orientation);
    dimensions_ok(pixels.width(), pixels.height())?;
    Ok((pixels, warnings))
}
fn output_format(input: ImageFormat, alpha: bool) -> (ImageFormat, &'static str) {
    match input {
        ImageFormat::Jpeg => (input, "jpg"),
        ImageFormat::WebP => (input, "webp"),
        ImageFormat::Bmp if !alpha => (input, "bmp"),
        _ => (ImageFormat::Png, "png"),
    }
}
fn make_plan(path: &Path, dir: &Path, options: ResizeOptions, pixels: &DynamicImage, input: ImageFormat, mut warnings: Vec<&'static str>) -> Result<ResizePlan> {
    let original = (pixels.width(), pixels.height());
    let target = target_dimensions(original, options)?;
    let (format, ext) = output_format(input, pixels.has_alpha());
    if format != input { warnings.push("BMP with alpha is saved as PNG to retain transparency"); }
    let mut output_name = path.file_stem().filter(|s| !s.is_empty()).ok_or(ResizeError::Invalid("Input has no valid file name"))?.to_os_string();
    output_name.push(format!("-{}x{}.{}", target.0, target.1, ext));
    // file_stem is a single path component, only a controlled suffix is added.
    let destination = dir.join(output_name);
    Ok(ResizePlan { original, target, destination, format, warnings })
}
fn ensure_absent(path: &Path) -> Result<()> {
    match fs::symlink_metadata(path) {
        Ok(_) => Err(ResizeError::Conflict(path.to_path_buf())),
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(()),
        Err(e) => Err(e.into()),
    }
}
/// Preview shares exactly the same geometry, orientation, output format and name.
/// It is read-only. Execution always recomputes and rechecks, even if a preview exists.
pub fn preview(path: &Path, output_dir: &Path, options: ResizeOptions, cancel: &impl ResizeCancellation) -> Result<ResizePlan> {
    cancelled(cancel)?;
    let dir = real_directory(output_dir)?;
    let (pixels, format, warnings) = decoded(path)?;
    cancelled(cancel)?;
    make_plan(path, &dir, options, &pixels, format, warnings)
}
pub(crate) fn scale(pixels: DynamicImage, target: (u32, u32)) -> DynamicImage {
    if (pixels.width(), pixels.height()) == target { return pixels; }
    if !pixels.has_alpha() { return pixels.resize_exact(target.0, target.1, FilterType::Lanczos3); }
    // The image crate's filter expects premultiplied alpha. Process it explicitly
    // to prevent fully transparent colored pixels bleeding into visible edges.
    let mut rgba = pixels.into_rgba8();
    for px in rgba.pixels_mut() {
        let a = u32::from(px.0[3]);
        for c in &mut px.0[..3] { *c = ((u32::from(*c) * a + 127) / 255) as u8; }
    }
    let mut out = imageops::resize(&rgba, target.0, target.1, FilterType::Lanczos3);
    for px in out.pixels_mut() {
        let a = u32::from(px.0[3]);
        for c in &mut px.0[..3] {
            *c = if a == 0 { 0 } else { ((u32::from(*c) * 255 + a / 2) / a).min(255) as u8 };
        }
    }
    DynamicImage::ImageRgba8(out)
}
pub(crate) fn contains_transparency(image: &DynamicImage) -> bool {
    if let Some(rgba) = image.as_rgba8() { rgba.pixels().any(|p| p.0[3] < 255) }
    else if let Some(la) = image.as_luma_alpha8() { la.pixels().any(|p| p.0[1] < 255) }
    else { false }
}
/// Only creates a new file via a private sibling temporary file and non-clobber
/// publication; the source is never opened for writing or renamed/deleted.
pub fn resize_one(path: &Path, output_dir: &Path, options: ResizeOptions, cancel: &impl ResizeCancellation) -> Result<ResizePlan> {
    resize_one_checked(path, output_dir, options, cancel, || Ok(()))
}
/// Optional trusted adapter identity/capability check at read, temporary output,
/// and final publication stages. The check must never solicit approval itself.
pub fn resize_one_checked(path: &Path, output_dir: &Path, options: ResizeOptions, cancel: &impl ResizeCancellation, validate: impl Fn() -> Result<()>) -> Result<ResizePlan> {
    cancelled(cancel)?;
    validate()?;
    let dir = real_directory(output_dir)?;
    let (pixels, input, warnings) = decoded(path)?;
    let plan = make_plan(path, &dir, options, &pixels, input, warnings)?;
    ensure_absent(&plan.destination)?;
    cancelled(cancel)?;
    let scaled = scale(pixels, plan.target);
    cancelled(cancel)?;
    validate()?;
    let alpha_present = contains_transparency(&scaled);
    let mut temporary = NamedTempFile::new_in(&dir)?;
    {
        let mut writer = BufWriter::new(temporary.as_file_mut());
        scaled.write_to(&mut writer, plan.format)?;
        writer.flush()?;
    }
    temporary.as_file().sync_all()?;
    cancelled(cancel)?;
    // Decode the written bytes to confirm the encoder actually produced the
    // intended dimensions/format. Drop scaled pixels first to bound memory.
    drop(scaled);
    let (verified, written_format, _) = decoded(temporary.path())?;
    if (verified.width(), verified.height()) != plan.target || written_format != plan.format
        || (alpha_present && !contains_transparency(&verified)) {
        return Err(ResizeError::Invalid("Output verification failed; no destination committed"));
    }
    drop(verified);
    // Re-check the selected directory and the destination, then make the final
    // name visible. The caller must enforce location/capability identity; this
    // is not a defence against a concurrently malicious directory replacement.
    if real_directory(output_dir)? != dir { return Err(ResizeError::Invalid("Destination directory changed")); }
    validate()?;
    ensure_absent(&plan.destination)?;
    cancelled(cancel)?;
    temporary.persist_noclobber(&plan.destination).map_err(|e| {
        if e.error.kind() == io::ErrorKind::AlreadyExists { ResizeError::Conflict(plan.destination.clone()) }
        else { ResizeError::Io(e.error) }
    })?;
    Ok(plan)
}
/// Sequential by design: bounded decoded memory, one output at a time. Errors
/// affect one file only. Cancellation is cooperative at file/stage boundaries;
/// a previously committed copy remains Saved, never falsely reported cancelled.
pub fn resize_batch(paths: &[PathBuf], output_dir: &Path, options: ResizeOptions, cancel: &impl ResizeCancellation, mut on_file: impl FnMut(usize, usize, &FileOutcome)) -> Result<Vec<FileOutcome>> {
    if paths.is_empty() || paths.len() > MAX_FILES { return Err(ResizeError::Invalid("Batch must contain 1–2048 source files")); }
    real_directory(output_dir)?;
    let mut outcomes = Vec::with_capacity(paths.len());
    for (i, path) in paths.iter().enumerate() {
        let state = match resize_one(path, output_dir, options, cancel) {
            Ok(plan) => FileState::Saved(plan),
            Err(ResizeError::Cancelled) => FileState::Cancelled,
            Err(e @ (ResizeError::Unsupported(_) | ResizeError::Conflict(_))) => FileState::Skipped(e),
            Err(e) => FileState::Failed(e),
        };
        let outcome = FileOutcome { source: path.clone(), state };
        on_file(i + 1, paths.len(), &outcome);
        outcomes.push(outcome);
    }
    Ok(outcomes)
}

#[cfg(test)]
#[path = "image_resize/tests.rs"]
mod tests;
