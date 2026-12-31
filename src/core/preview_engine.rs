use crate::core::image_ops::{crop_and_resize_bilinear, draw_crop_guide};
use crate::core::zoom_engine::{compute_crop_rect, interpolate_state, Keyframe};
use image::codecs::jpeg::JpegEncoder;
use image::{ExtendedColorType, ImageFormat};
use std::io::Read;
use std::process::{Command, Stdio};

pub const PREVIEW_LIMIT_SECS: f64 = 30.0;
pub const PREVIEW_MAX_FPS: f64 = 24.0;
pub const PREVIEW_MAX_W: u32 = 560;
pub const PREVIEW_MAX_H: u32 = 315;

#[derive(Clone)]
pub struct PreviewData {
    pub video_path: String,
    pub proxy_w: u32,
    pub proxy_h: u32,
    pub effective_fps: f64,
    pub full_duration: f64,
    pub preview_duration: f64,
    pub transitions: Vec<f64>,
    pub keyframes: Vec<Keyframe>,
    pub proxy_frames: Vec<Vec<u8>>,
    pub has_face_model: bool,
}

fn read_exact_or_eof(reader: &mut impl Read, buf: &mut [u8]) -> std::io::Result<usize> {
    let mut filled = 0;
    while filled < buf.len() {
        match reader.read(&mut buf[filled..]) {
            Ok(0) => break,
            Ok(n) => filled += n,
            Err(e) if e.kind() == std::io::ErrorKind::Interrupted => continue,
            Err(e) => return Err(e),
        }
    }
    Ok(filled)
}

pub fn fit_dimensions_even(src_w: u32, src_h: u32, max_w: u32, max_h: u32) -> (u32, u32) {
    let ratio = (max_w as f64 / src_w.max(1) as f64).min(max_h as f64 / src_h.max(1) as f64);
    let mut w = ((src_w as f64 * ratio).round() as u32).max(2);
    let mut h = ((src_h as f64 * ratio).round() as u32).max(2);
    if w % 2 != 0 {
        w = w.saturating_sub(1).max(2);
    }
    if h % 2 != 0 {
        h = h.saturating_sub(1).max(2);
    }
    (w, h)
}

/// Constrói o cache proxy de até 30 segundos comprimido em JPEG na RAM.
pub fn build_proxy_cache(
    video_path: &str,
    proxy_w: u32,
    proxy_h: u32,
    effective_fps: f64,
    preview_duration: f64,
) -> Result<Vec<Vec<u8>>, String> {
    let mut child = Command::new("ffmpeg")
        .args([
            "-loglevel",
            "error",
            "-t",
            &format!("{preview_duration:.3}"),
            "-i",
            video_path,
            "-an",
            "-vf",
            &format!("fps={effective_fps:.3},scale={proxy_w}:{proxy_h}"),
            "-f",
            "rawvideo",
            "-pix_fmt",
            "rgb24",
            "pipe:1",
        ])
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .map_err(|_| {
            "FFmpeg não encontrado no sistema. Instale com: sudo apt install ffmpeg".to_string()
        })?;

    let Some(mut stdout) = child.stdout.take() else {
        return Err("Falha ao abrir saída de vídeo do FFmpeg.".to_string());
    };

    let frame_size = (proxy_w * proxy_h * 3) as usize;
    let mut raw = vec![0u8; frame_size];
    let mut proxy_frames = Vec::with_capacity((preview_duration * effective_fps).ceil() as usize);

    loop {
        let read = read_exact_or_eof(&mut stdout, &mut raw)
            .map_err(|e| format!("Erro lendo frames para prévia: {e}"))?;
        if read < frame_size {
            break;
        }

        let mut jpeg = Vec::with_capacity(24 * 1024);
        let mut encoder = JpegEncoder::new_with_quality(&mut jpeg, 82);
        encoder
            .encode(&raw, proxy_w, proxy_h, ExtendedColorType::Rgb8)
            .map_err(|e| format!("Falha ao comprimir frame proxy: {e}"))?;
        proxy_frames.push(jpeg);
    }

    let _ = child.wait();
    Ok(proxy_frames)
}

impl PreviewData {
    pub fn render_frame(&self, timestamp: f64, show_guide: bool) -> Option<(Vec<u8>, u32, u32, f64)> {
        if self.proxy_frames.is_empty() {
            return None;
        }

        let clamped_t = timestamp.clamp(0.0, self.preview_duration);
        let idx = ((clamped_t * self.effective_fps).round() as usize)
            .min(self.proxy_frames.len() - 1);

        let img = image::load_from_memory_with_format(
            &self.proxy_frames[idx],
            ImageFormat::Jpeg,
        )
        .ok()?;
        let rgb = img.to_rgb8();
        let (pw, ph) = (rgb.width(), rgb.height());
        let mut frame = rgb.into_raw();

        let (scale, anchor_x, anchor_y) = interpolate_state(&self.keyframes, clamped_t);
        let (x1, y1, crop_w, crop_h) = compute_crop_rect(pw, ph, scale, anchor_x, anchor_y);

        if show_guide {
            if scale > 1.001 {
                draw_crop_guide(&mut frame, pw, ph, x1, y1, crop_w, crop_h, anchor_x, anchor_y);
            }
            Some((frame, pw, ph, scale))
        } else if scale > 1.001 {
            let zoomed =
                crop_and_resize_bilinear(&frame, pw, ph, x1, y1, crop_w, crop_h, pw, ph);
            Some((zoomed, pw, ph, scale))
        } else {
            Some((frame, pw, ph, scale))
        }
    }
}
