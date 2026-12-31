use regex::Regex;
use rustface::{Detector, ImageData};
use std::io::Read;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

#[derive(Debug, Clone)]
pub struct VideoMetadata {
    pub fps: f64,
    pub width: u32,
    pub height: u32,
    pub total_frames: u64,
    pub duration: f64,
}

fn parse_frame_rate(raw: &str) -> Option<f64> {
    let trimmed = raw.trim();
    if let Some((num_s, den_s)) = trimmed.split_once('/') {
        let num = num_s.parse::<f64>().ok()?;
        let den = den_s.parse::<f64>().ok()?;
        if den > 0.0 && num > 0.0 {
            return Some(num / den);
        }
        return None;
    }
    trimmed.parse::<f64>().ok().filter(|&v| v > 0.0)
}

pub fn get_video_metadata(video_path: &str) -> Result<VideoMetadata, String> {
    let output = Command::new("ffprobe")
        .args([
            "-v",
            "error",
            "-select_streams",
            "v:0",
            "-show_entries",
            "stream=width,height,r_frame_rate,duration",
            "-show_entries",
            "format=duration",
            "-of",
            "default=noprint_wrappers=1:nokey=0",
            video_path,
        ])
        .output()
        .map_err(|_| {
            "ffprobe não encontrado. Instale o FFmpeg: sudo apt install ffmpeg".to_string()
        })?;

    if !output.status.success() {
        return Err(format!(
            "Não foi possível ler metadados do vídeo:\n{}",
            String::from_utf8_lossy(&output.stderr)
        ));
    }

    let stdout = String::from_utf8_lossy(&output.stdout);
    let mut width = 0u32;
    let mut height = 0u32;
    let mut fps = 30.0f64;
    let mut duration = 0.0f64;

    for line in stdout.lines() {
        if let Some((key, val)) = line.split_once('=') {
            let v = val.trim();
            match key.trim() {
                "width" => width = v.parse::<u32>().unwrap_or(0),
                "height" => height = v.parse::<u32>().unwrap_or(0),
                "r_frame_rate" => {
                    if let Some(parsed) = parse_frame_rate(v) {
                        fps = parsed;
                    }
                }
                "duration" if duration <= 0.0 => {
                    if let Ok(d) = v.parse::<f64>() {
                        if d > 0.0 {
                            duration = d;
                        }
                    }
                }
                _ => {}
            }
        }
    }

    if width == 0 || height == 0 {
        return Err("Dimensões do vídeo inválidas ou arquivo não suportado.".to_string());
    }

    let total_frames = (duration * fps).round() as u64;
    Ok(VideoMetadata {
        fps,
        width,
        height,
        total_frames,
        duration,
    })
}

pub fn detect_speech_transitions(
    media_path: &str,
    min_interval: f64,
    noise_db: &str,
    min_silence: f64,
    max_duration: Option<f64>,
) -> Result<Vec<f64>, String> {
    let mut cmd = Command::new("ffmpeg");
    if let Some(max_d) = max_duration {
        if max_d > 0.0 {
            cmd.args(["-t", &format!("{max_d:.3}")]);
        }
    }

    let filter = format!("silencedetect=noise={noise_db}:d={min_silence}");
    let output = cmd
        .args(["-i", media_path, "-vn", "-af", &filter, "-f", "null", "-"])
        .stdout(Stdio::null())
        .stderr(Stdio::piped())
        .output()
        .map_err(|_| {
            "FFmpeg não encontrado no sistema. Instale com: sudo apt install ffmpeg".to_string()
        })?;

    let stderr = String::from_utf8_lossy(&output.stderr);
    let re = Regex::new(r"silence_end:\s*([0-9.]+)").map_err(|e| e.to_string())?;

    let mut transitions = vec![0.0];
    for cap in re.captures_iter(&stderr) {
        if let Some(m) = cap.get(1) {
            if let Ok(t) = m.as_str().parse::<f64>() {
                if let Some(max_d) = max_duration {
                    if t >= max_d {
                        break;
                    }
                }
                let last = *transitions.last().unwrap_or(&0.0);
                if t - last >= min_interval {
                    transitions.push((t * 1000.0).round() / 1000.0);
                }
            }
        }
    }

    Ok(transitions)
}

fn find_face_model_path() -> Option<PathBuf> {
    let candidates = [
        PathBuf::from("models/seeta_fd_frontal_v1.0.bin"),
        PathBuf::from("seeta_fd_frontal_v1.0.bin"),
    ];
    for path in candidates {
        if path.is_file() {
            return Some(path);
        }
    }
    if let Ok(exe) = std::env::current_exe() {
        if let Some(dir) = exe.parent() {
            let p1 = dir.join("models/seeta_fd_frontal_v1.0.bin");
            if p1.is_file() {
                return Some(p1);
            }
            let p2 = dir.join("seeta_fd_frontal_v1.0.bin");
            if p2.is_file() {
                return Some(p2);
            }
        }
    }
    None
}

pub struct FaceDetector {
    detector: Option<Box<dyn Detector>>,
}

impl FaceDetector {
    pub fn load() -> Self {
        let Some(model_path) = find_face_model_path() else {
            return Self { detector: None };
        };
        Self::from_path(&model_path)
    }

    fn from_path(path: &Path) -> Self {
        let path_str = path.to_string_lossy();
        match rustface::create_detector(&path_str) {
            Ok(mut det) => {
                det.set_min_face_size(24);
                det.set_score_thresh(2.0);
                det.set_pyramid_scale_factor(0.8_f32);
                det.set_slide_window_step(4, 4);
                Self {
                    detector: Some(det),
                }
            }
            Err(_) => Self { detector: None },
        }
    }

    pub fn has_model(&self) -> bool {
        self.detector.is_some()
    }

    pub fn detect_anchor(
        &mut self,
        video_path: &str,
        timestamp: f64,
        src_w: u32,
        src_h: u32,
    ) -> (f64, f64) {
        let Some(det) = self.detector.as_mut() else {
            // Ancoragem superior-central segura caso o arquivo seeta_fd_frontal_v1.0.bin não esteja presente
            return (0.5, 0.40);
        };

        let detect_w = src_w.min(480).max(2);
        let scale_ratio = detect_w as f64 / src_w.max(1) as f64;
        let detect_h = ((src_h as f64 * scale_ratio).round() as u32).max(2);
        let expected_len = (detect_w * detect_h) as usize;

        let Ok(mut child) = Command::new("ffmpeg")
            .args([
                "-loglevel",
                "error",
                "-ss",
                &format!("{timestamp:.3}"),
                "-i",
                video_path,
                "-frames:v",
                "1",
                "-vf",
                &format!("scale={detect_w}:{detect_h}"),
                "-f",
                "rawvideo",
                "-pix_fmt",
                "gray",
                "pipe:1",
            ])
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
        else {
            return (0.5, 0.40);
        };

        let mut gray = Vec::with_capacity(expected_len);
        if let Some(mut stdout) = child.stdout.take() {
            let _ = stdout.read_to_end(&mut gray);
        }
        let _ = child.wait();

        if gray.len() < expected_len {
            return (0.5, 0.40);
        }
        gray.truncate(expected_len);

        let mut image = ImageData::new(&gray, detect_w, detect_h);
        let faces = det.detect(&mut image);

        let best = faces
            .into_iter()
            .max_by_key(|f| (f.bbox().width() as u64) * (f.bbox().height() as u64));

        if let Some(face) = best {
            let b = face.bbox();
            let cx = ((b.x() as f64 + b.width() as f64 / 2.0) / detect_w as f64).clamp(0.0, 1.0);
            let cy = ((b.y() as f64 + b.height() as f64 / 2.0) / detect_h as f64).clamp(0.0, 1.0);
            return (cx, cy);
        }

        (0.5, 0.40)
    }
}
