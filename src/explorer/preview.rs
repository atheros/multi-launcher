use super::{association, checked_file, read_text, tr};
use anyhow::{Result, ensure};
use gpui::RenderImage;
use image::{
    AnimationDecoder, DynamicImage, Frame, ImageDecoder, ImageFormat, ImageReader, Limits,
    codecs::{gif::GifDecoder, webp::WebPDecoder},
};
use std::{
    io::{Cursor, Read},
    path::Path,
    sync::Arc,
};

pub enum Preview {
    Text(String),
    Image(Arc<RenderImage>),
    Binary(association::Status),
    Error(String),
}

pub fn image_format(path: &Path) -> Option<ImageFormat> {
    use ImageFormat::*;
    ImageFormat::from_extension(path.extension()?)
        .filter(|f| matches!(f, Png | Jpeg | Gif | Bmp | WebP | Ico))
}

const MAX_FILE: u64 = 32 * 1024 * 1024;
const MAX_DECODED: u64 = 128 * 1024 * 1024;
const MAX_SIDE: u32 = 8192;
const TOO_LARGE: &str = "Image exceeds the preview limit";

pub(super) fn load(repo: &Path, path: &Path) -> Result<Preview> {
    let file = checked_file(repo, path)?;
    let Some(format) = image_format(path) else {
        return Ok(match read_text(file)? {
            Some(text) => Preview::Text(text),
            None => Preview::Binary(association::check(path)),
        });
    };
    Ok(Preview::Image(load_image(file, format)?))
}

pub(crate) fn local_image(repo: &Path, path: &Path) -> Result<Arc<RenderImage>> {
    let format = image_format(path).ok_or_else(|| anyhow::anyhow!(tr("Invalid image")))?;
    load_image(checked_file(repo, path)?, format)
}

fn load_image(file: std::fs::File, format: ImageFormat) -> Result<Arc<RenderImage>> {
    let mut bytes = vec![];
    file.take(MAX_FILE + 1).read_to_end(&mut bytes)?;
    ensure!(bytes.len() as u64 <= MAX_FILE, tr(TOO_LARGE));
    Ok(Arc::new(decode(&bytes, format)?))
}

fn decode(bytes: &[u8], format: ImageFormat) -> Result<RenderImage> {
    let mut limits = Limits::default();
    limits.max_image_width = Some(MAX_SIDE);
    limits.max_image_height = Some(MAX_SIDE);
    limits.max_alloc = Some(MAX_DECODED);
    let input = Cursor::new(bytes);
    let mut frames = match format {
        ImageFormat::Gif => animation(GifDecoder::new(input)?, limits)?,
        ImageFormat::WebP => {
            let mut decoder = WebPDecoder::new(input)?;
            if decoder.has_animation() {
                decoder.set_background_color(image::Rgba([0; 4]))?;
                animation(decoder, limits)?
            } else {
                decoder.set_limits(limits)?;
                still(decoder)?
            }
        }
        _ => {
            let mut reader = ImageReader::with_format(input, format);
            reader.limits(limits);
            still(reader.into_decoder()?)?
        }
    };
    ensure!(!frames.is_empty(), tr("Invalid image"));
    // GPUI stores BGRA pixels, including in animated frames.
    for frame in &mut frames {
        for pixel in frame.buffer_mut().chunks_exact_mut(4) {
            pixel.swap(0, 2);
        }
    }
    Ok(RenderImage::new(frames))
}

fn still(mut decoder: impl ImageDecoder) -> Result<Vec<Frame>> {
    let (w, h) = decoder.dimensions();
    ensure!(
        decoder.total_bytes().max(w as u64 * h as u64 * 4) <= MAX_DECODED,
        tr(TOO_LARGE)
    );
    let orientation = decoder.orientation()?;
    let mut image = DynamicImage::from_decoder(decoder)?;
    image.apply_orientation(orientation);
    Ok(vec![Frame::new(image.into_rgba8())])
}

fn animation<'a>(
    mut decoder: impl ImageDecoder + AnimationDecoder<'a>,
    limits: Limits,
) -> Result<Vec<Frame>> {
    decoder.set_limits(limits)?;
    let (w, h) = decoder.dimensions();
    let frame_bytes = w as u64 * h as u64 * 4;
    ensure!(frame_bytes > 0 && frame_bytes <= MAX_DECODED, tr(TOO_LARGE));
    let max_frames = (MAX_DECODED / frame_bytes).min(512) as usize;
    let mut frames = vec![];
    for frame in decoder.into_frames() {
        ensure!(frames.len() < max_frames, tr(TOO_LARGE));
        frames.push(frame?);
    }
    Ok(frames)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    #[test]
    fn binary_previews_are_distinct_from_text_and_path_errors() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("sample.bin");
        assert!(load(dir.path(), &file).is_err());
        for bytes in [&b"\x00hello"[..], b"bad\xff", b"%PDF-1.4"] {
            fs::write(&file, bytes).unwrap();
            assert!(matches!(
                load(dir.path(), &file).unwrap(),
                Preview::Binary(_)
            ));
        }
        fs::File::options()
            .write(true)
            .open(&file)
            .unwrap()
            .set_len(super::super::FILE_LIMIT + 2)
            .unwrap();
        assert!(matches!(
            load(dir.path(), &file).unwrap(),
            Preview::Binary(_)
        ));
        fs::write(&file, "Hello").unwrap();
        assert!(matches!(load(dir.path(), &file).unwrap(), Preview::Text(_)));
        fs::write(&file, vec![b'a'; super::super::FILE_LIMIT as usize + 1]).unwrap();
        assert!(load(dir.path(), &file).is_err());
    }

    #[test]
    fn supported_images_decode_and_keep_dimensions_and_colors() {
        let dir = tempfile::tempdir().unwrap();
        for ext in ["PNG", "jpg", "jpeg", "gif", "bmp", "webp", "ico"] {
            let path = dir.path().join(format!("test.{ext}"));
            let pixels = image::RgbImage::from_pixel(3, 3, image::Rgb([240, 20, 10]));
            let image = DynamicImage::ImageRgb8(pixels);
            if ext == "ico" {
                image.to_rgba8().save(&path).unwrap();
            } else {
                image.save(&path).unwrap();
            }
            let Preview::Image(data) = load(dir.path(), &path).unwrap() else {
                panic!("{ext}")
            };
            assert_eq!(data.size(0).width.0, 3);
            let bgra = data.as_bytes(0).unwrap();
            assert!(bgra[0] < 30 && bgra[2] > 220 && bgra[3] == 255, "{ext}");
        }
    }

    #[test]
    fn application_icon_decodes() {
        let icon = decode(
            include_bytes!("../../assets/Multi-Launcher.ico"),
            ImageFormat::Ico,
        )
        .unwrap();
        assert!(icon.size(0).width.0 > 0);
    }

    #[test]
    fn animation_keeps_frames_and_rejects_corrupt_images() {
        let mut bytes = vec![];
        let frames = (0..2).map(|_| Frame::new(image::RgbaImage::new(4, 4)));
        image::codecs::gif::GifEncoder::new(&mut bytes)
            .encode_frames(frames)
            .unwrap();
        assert_eq!(decode(&bytes, ImageFormat::Gif).unwrap().frame_count(), 2);
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("broken.png");
        fs::write(&path, "broken").unwrap();
        assert!(load(dir.path(), &path).is_err());
        assert!(image_format(Path::new("source.rs")).is_none());
    }
}
