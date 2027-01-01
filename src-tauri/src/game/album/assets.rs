use image::imageops::FilterType;
use image::{DynamicImage, ImageFormat, ImageReader, Limits};
use std::fs;
use std::io::Cursor;
use std::path::{Path, PathBuf};

pub const MAX_ALBUM_IMPORT_FILES: usize = 100;
pub const MAX_ALBUM_FILE_BYTES: u64 = 128 * 1024 * 1024;
const MAX_ALBUM_PIXELS: u64 = 32 * 1024 * 1024;
const MAX_DECODE_ALLOC: u64 = 256 * 1024 * 1024;
const THUMBNAIL_MAX_EDGE: u32 = 640;
const THUMBNAIL_QUALITY: f32 = 82.0;

pub struct PreparedAlbumImage {
    pub id: String,
    pub source_path: String,
    pub extension: String,
    pub original_name: String,
    pub width: i32,
    pub height: i32,
    pub original_target: PathBuf,
    pub thumbnail_target: PathBuf,
    original_part: PathBuf,
    thumbnail_part: PathBuf,
}

impl PreparedAlbumImage {
    pub async fn discard_parts(&self) {
        remove_file_if_exists(&self.original_part).await;
        remove_file_if_exists(&self.thumbnail_part).await;
    }

    pub async fn promote(&self) -> Result<(), String> {
        for target in [&self.original_target, &self.thumbnail_target] {
            if let Some(parent) = target.parent() {
                tokio::fs::create_dir_all(parent)
                    .await
                    .map_err(|error| format!("创建相册资产目录失败: {error}"))?;
            }
        }
        tokio::fs::rename(&self.original_part, &self.original_target)
            .await
            .map_err(|error| format!("提交相册原图失败: {error}"))?;
        if let Err(error) = tokio::fs::rename(&self.thumbnail_part, &self.thumbnail_target).await {
            remove_file_if_exists(&self.original_target).await;
            return Err(format!("提交相册缩略图失败: {error}"));
        }
        Ok(())
    }

    pub async fn remove_targets(&self) {
        remove_file_if_exists(&self.original_target).await;
        remove_file_if_exists(&self.thumbnail_target).await;
    }
}

#[derive(Debug)]
struct DecodedAlbumImage {
    extension: &'static str,
    original_name: String,
    width: u32,
    height: u32,
    bytes: Vec<u8>,
    thumbnail: Vec<u8>,
}

pub async fn prepare(
    root: &Path,
    game_id: i32,
    source: PathBuf,
) -> Result<PreparedAlbumImage, String> {
    if !source.is_absolute() {
        return Err("只能导入路径选择器返回的本地图片".into());
    }
    let id = uuid::Uuid::now_v7().to_string();
    let source_path = source.to_string_lossy().into_owned();
    let decoded = tokio::task::spawn_blocking(move || decode_file(&source))
        .await
        .map_err(|error| format!("读取相册图片任务失败: {error}"))??;
    let original_target = original_path(root, game_id, &id, decoded.extension)?;
    let thumbnail_target = thumbnail_path(root, game_id, &id)?;
    let staging = root.join("albums/.staging");
    let original_part = staging.join(format!("{id}.original.{}_part", decoded.extension));
    let thumbnail_part = staging.join(format!("{id}.thumbnail_webp.part"));
    write_part(&original_part, &decoded.bytes).await?;
    if let Err(error) = write_part(&thumbnail_part, &decoded.thumbnail).await {
        remove_file_if_exists(&original_part).await;
        return Err(error);
    }
    Ok(PreparedAlbumImage {
        id,
        source_path,
        extension: decoded.extension.to_string(),
        original_name: decoded.original_name,
        width: i32::try_from(decoded.width).map_err(|_| "图片宽度超出支持范围".to_string())?,
        height: i32::try_from(decoded.height).map_err(|_| "图片高度超出支持范围".to_string())?,
        original_target,
        thumbnail_target,
        original_part,
        thumbnail_part,
    })
}

fn decode_file(source: &Path) -> Result<DecodedAlbumImage, String> {
    let metadata =
        fs::symlink_metadata(source).map_err(|error| format!("无法读取来源图片: {error}"))?;
    if !metadata.file_type().is_file() {
        return Err("来源不是普通图片文件".into());
    }
    if metadata.len() > MAX_ALBUM_FILE_BYTES {
        return Err("图片超过 128 MiB 上限".into());
    }
    let original_name = display_name(source);
    let bytes = fs::read(source).map_err(|error| format!("读取图片失败: {error}"))?;
    if bytes.is_empty() {
        return Err("图片文件为空".into());
    }

    let mut limits = Limits::default();
    limits.max_image_width = Some(16_384);
    limits.max_image_height = Some(16_384);
    limits.max_alloc = Some(MAX_DECODE_ALLOC);
    let mut reader = ImageReader::new(Cursor::new(bytes.as_slice()))
        .with_guessed_format()
        .map_err(|error| format!("识别图片格式失败: {error}"))?;
    let format = reader
        .format()
        .ok_or_else(|| "无法识别图片格式".to_string())?;
    let extension = match format {
        ImageFormat::Png => "png",
        ImageFormat::Jpeg => "jpg",
        ImageFormat::WebP => "webp",
        ImageFormat::Bmp => "bmp",
        _ => return Err("仅支持 PNG、JPEG、WebP 和 BMP 图片".into()),
    };
    reader.limits(limits);
    let image = reader
        .decode()
        .map_err(|error| format!("图片已损坏或超出可处理范围: {error}"))?;
    let (width, height) = (image.width(), image.height());
    if u64::from(width) * u64::from(height) > MAX_ALBUM_PIXELS {
        return Err("图片像素超过 3200 万上限".into());
    }
    let thumbnail = generate_thumbnail(&image)?;
    Ok(DecodedAlbumImage {
        extension,
        original_name,
        width,
        height,
        bytes,
        thumbnail,
    })
}

fn generate_thumbnail(image: &DynamicImage) -> Result<Vec<u8>, String> {
    let resized = if image.width() > THUMBNAIL_MAX_EDGE || image.height() > THUMBNAIL_MAX_EDGE {
        image.resize(THUMBNAIL_MAX_EDGE, THUMBNAIL_MAX_EDGE, FilterType::Lanczos3)
    } else {
        image.clone()
    };
    let rgba = resized.into_rgba8();
    let mut config = webp::WebPConfig::new()
        .ok()
        .ok_or_else(|| "无法初始化缩略图编码器".to_string())?;
    config.quality = THUMBNAIL_QUALITY;
    config.method = 4;
    config.alpha_quality = 100;
    webp::Encoder::from_rgba(&rgba, rgba.width(), rgba.height())
        .encode_advanced(&config)
        .map(|encoded| encoded.to_vec())
        .map_err(|error| format!("生成缩略图失败: {error:?}"))
}

fn display_name(path: &Path) -> String {
    let name = path
        .file_name()
        .map(|name| name.to_string_lossy().into_owned())
        .unwrap_or_default();
    let sanitized: String = name
        .chars()
        .map(|character| {
            if character.is_control() {
                ' '
            } else {
                character
            }
        })
        .take(255)
        .collect();
    let truncated = sanitized.trim();
    if truncated.is_empty() {
        "image".into()
    } else {
        truncated.to_string()
    }
}

pub fn album_root(root: &Path, game_id: i32) -> Result<PathBuf, String> {
    if game_id <= 0 {
        return Err("无效的游戏 ID".into());
    }
    Ok(root.join("albums").join(game_id.to_string()))
}

pub fn original_path(
    root: &Path,
    game_id: i32,
    id: &str,
    extension: &str,
) -> Result<PathBuf, String> {
    validate_id(id)?;
    if !matches!(extension, "png" | "jpg" | "webp" | "bmp") {
        return Err("无效的相册图片格式".into());
    }
    Ok(album_root(root, game_id)?
        .join("originals")
        .join(format!("{id}.{extension}")))
}

pub fn thumbnail_path(root: &Path, game_id: i32, id: &str) -> Result<PathBuf, String> {
    validate_id(id)?;
    Ok(album_root(root, game_id)?
        .join("thumbs")
        .join(format!("{id}.webp")))
}

fn validate_id(id: &str) -> Result<(), String> {
    uuid::Uuid::parse_str(id)
        .map(|_| ())
        .map_err(|_| "无效的相册图片 ID".to_string())
}

async fn write_part(path: &Path, bytes: &[u8]) -> Result<(), String> {
    if let Some(parent) = path.parent() {
        tokio::fs::create_dir_all(parent)
            .await
            .map_err(|error| format!("创建相册目录失败: {error}"))?;
    }
    let result = async {
        let mut file = tokio::fs::File::create(path)
            .await
            .map_err(|error| error.to_string())?;
        tokio::io::AsyncWriteExt::write_all(&mut file, bytes)
            .await
            .map_err(|error| error.to_string())?;
        file.sync_all().await.map_err(|error| error.to_string())?;
        Ok::<_, String>(())
    }
    .await;
    if result.is_err() {
        remove_file_if_exists(path).await;
    }
    result.map_err(|error| format!("写入相册临时文件失败: {error}"))
}

pub async fn remove_file_if_exists(path: &Path) -> bool {
    match tokio::fs::remove_file(path).await {
        Ok(()) => true,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => true,
        Err(error) => {
            log::warn!("清理相册文件失败 {}: {error}", path.display());
            false
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use image::{GenericImageView, ImageBuffer, Rgb};
    use std::io::Write;

    fn temporary_root() -> PathBuf {
        std::env::temp_dir().join(format!("reina-album-tests-{}", uuid::Uuid::now_v7()))
    }

    fn write_png(path: &Path, width: u32, height: u32) {
        let pixels = ImageBuffer::from_fn(width, height, |x, y| {
            Rgb([(x % 256) as u8, (y % 256) as u8, ((x + y) % 256) as u8])
        });
        pixels.save(path).unwrap();
    }

    #[tokio::test]
    async fn prepares_original_and_bounded_webp_thumbnail() {
        let root = temporary_root();
        let source_dir = root.join("source");
        fs::create_dir_all(&source_dir).unwrap();
        let source = source_dir.join("大厅.png");
        write_png(&source, 1280, 720);
        let prepared = prepare(&root, 7, source).await.unwrap();
        assert_eq!(prepared.width, 1280);
        assert_eq!(prepared.height, 720);
        assert_eq!(prepared.original_name, "大厅.png");
        prepared.promote().await.unwrap();
        let thumbnail = image::open(&prepared.thumbnail_target).unwrap();
        assert_eq!(thumbnail.dimensions(), (640, 360));
        assert!(prepared.original_target.is_file());
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn rejects_unsafe_paths_and_oversized_sources() {
        let root = temporary_root();
        assert!(original_path(&root, 1, "../outside", "png").is_err());
        assert!(original_path(&root, 0, &uuid::Uuid::now_v7().to_string(), "png").is_err());
        fs::create_dir_all(root.join("source")).unwrap();
        let source = root.join("source/large.png");
        let mut file = fs::File::create(&source).unwrap();
        write_png(&root.join("small.png"), 2, 2);
        file.write_all(&fs::read(root.join("small.png")).unwrap())
            .unwrap();
        file.set_len(MAX_ALBUM_FILE_BYTES + 1).unwrap();
        assert!(decode_file(&source).unwrap_err().contains("128 MiB"));
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn rejects_content_disguised_as_another_extension() {
        let root = temporary_root();
        fs::create_dir_all(&root).unwrap();
        let source = root.join("not-image.jpg");
        fs::write(&source, b"plain text").unwrap();
        assert!(decode_file(&source).is_err());
        fs::remove_dir_all(root).unwrap();
    }
}
