use image::{ImageFormat, ImageReader, Limits};
use std::io::{Cursor, Read};

pub const MAX_BYTES: usize = 8 * 1024 * 1024;

#[derive(Debug, thiserror::Error)]
#[error("单张封面不能超过 8 MiB")]
pub struct TooLarge;

/// The only image formats/limits accepted for collection covers, for all write transports.
pub struct Cover {
    pub name: String,
    pub mime: &'static str,
    pub bytes: Vec<u8>,
}

impl Cover {
    pub fn read(name: String, input: impl Read) -> anyhow::Result<Self> {
        let mut bytes = Vec::new();
        input.take(MAX_BYTES as u64 + 1).read_to_end(&mut bytes)?;
        Self::decode(name, bytes)
    }

    pub fn decode(name: String, bytes: Vec<u8>) -> anyhow::Result<Self> {
        if bytes.len() > MAX_BYTES {
            return Err(TooLarge.into());
        }
        let Some(format @ (ImageFormat::Png | ImageFormat::Jpeg | ImageFormat::WebP)) =
            image::guess_format(&bytes).ok()
        else {
            anyhow::bail!("请选择 PNG、JPEG 或 WebP 图片");
        };
        let mut reader = ImageReader::with_format(Cursor::new(&bytes), format);
        let mut limits = Limits::default();
        limits.max_image_width = Some(8192);
        limits.max_image_height = Some(8192);
        limits.max_alloc = Some(128 * 1024 * 1024);
        reader.limits(limits);
        reader
            .decode()
            .map_err(|_| anyhow::anyhow!("封面无法解码或图片尺寸过大"))?;
        Ok(Self {
            name,
            mime: format.to_mime_type(),
            bytes,
        })
    }
}
