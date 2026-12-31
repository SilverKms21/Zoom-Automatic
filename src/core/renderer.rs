use crate::core::analyzer::VideoMetadata;
use crate::core::image_ops::crop_and_resize_bicubic_parallel;
use crate::core::zoom_engine::{compute_crop_rect, interpolate_state, Keyframe};
use std::io::{Read, Write};
use std::process::{Command, Stdio};
use std::thread;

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

/// Exportação em passagem única via pipe: FFmpeg decoder -> Rust (Bicúbico/Rayon) -> FFmpeg H.264.
pub fn render_zoomed_video<F>(
    input_path: &str,
    output_path: &str,
    meta: &VideoMetadata,
    keyframes: &[Keyframe],
    max_duration: Option<f64>,
    mut on_progress: F,
) -> Result<(), String>
where
    F: FnMut(u32),
{
    let target_duration = max_duration
        .map(|d| d.min(meta.duration))
        .unwrap_or(meta.duration);
    let target_frames = ((target_duration * meta.fps).round() as u64).max(1);

    let mut dec_cmd = Command::new("ffmpeg");
    dec_cmd.args(["-loglevel", "error"]);
    if let Some(d) = max_duration {
        if d > 0.0 {
            dec_cmd.args(["-t", &format!("{d:.3}")]);
        }
    }
    let mut decoder = dec_cmd
        .args([
            "-i",
            input_path,
            "-an",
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

    let mut enc_cmd = Command::new("ffmpeg");
    enc_cmd.args([
        "-y",
        "-f",
        "rawvideo",
        "-pix_fmt",
        "rgb24",
        "-s",
        &format!("{}x{}", meta.width, meta.height),
        "-r",
        &format!("{:.6}", meta.fps),
        "-i",
        "pipe:0",
    ]);
    if let Some(d) = max_duration {
        if d > 0.0 {
            enc_cmd.args(["-t", &format!("{d:.3}")]);
        }
    }
    let mut encoder = enc_cmd
        .args([
            "-i",
            input_path,
            "-vf",
            "pad=ceil(iw/2)*2:ceil(ih/2)*2",
            "-c:v",
            "libx264",
            "-preset",
            "fast",
            "-crf",
            "18",
            "-pix_fmt",
            "yuv420p",
            "-c:a",
            "copy",
            "-map",
            "0:v:0",
            "-map",
            "1:a:0?",
            "-shortest",
            output_path,
        ])
        .stdin(Stdio::piped())
        .stdout(Stdio::null())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|e| format!("Falha ao iniciar codificador FFmpeg: {e}"))?;

    // Drena o stderr do encoder em thread separada para evitar deadlock do pipe
    let enc_stderr = encoder.stderr.take();
    let stderr_handle = thread::spawn(move || {
        let mut logs = String::new();
        if let Some(mut err) = enc_stderr {
            let _ = err.read_to_string(&mut logs);
        }
        logs
    });

    let Some(mut dec_stdout) = decoder.stdout.take() else {
        return Err("Falha ao ler saída do decodificador FFmpeg.".to_string());
    };
    let Some(mut enc_stdin) = encoder.stdin.take() else {
        return Err("Falha ao abrir entrada do codificador FFmpeg.".to_string());
    };

    let frame_size = (meta.width * meta.height * 3) as usize;
    let mut in_buf = vec![0u8; frame_size];
    let mut out_buf = vec![0u8; frame_size];

    let mut frame_idx = 0u64;
    loop {
        if max_duration.is_some() && frame_idx >= target_frames {
            break;
        }
        let read = read_exact_or_eof(&mut dec_stdout, &mut in_buf)
            .map_err(|e| format!("Erro ao decodificar frame: {e}"))?;
        if read < frame_size {
            break;
        }

        let current_time = frame_idx as f64 / meta.fps.max(1.0);
        let (scale, anchor_x, anchor_y) = interpolate_state(keyframes, current_time);

        if scale > 1.001 {
            let (x1, y1, crop_w, crop_h) =
                compute_crop_rect(meta.width, meta.height, scale, anchor_x, anchor_y);
            crop_and_resize_bicubic_parallel(
                &in_buf,
                meta.width,
                meta.height,
                x1,
                y1,
                crop_w,
                crop_h,
                meta.width,
                meta.height,
                &mut out_buf,
            );
            enc_stdin
                .write_all(&out_buf)
                .map_err(|e| format!("Erro ao enviar frame ao encoder: {e}"))?;
        } else {
            enc_stdin
                .write_all(&in_buf)
                .map_err(|e| format!("Erro ao enviar frame ao encoder: {e}"))?;
        }

        frame_idx += 1;
        if frame_idx % 8 == 0 {
            let pct = ((frame_idx as f64 / target_frames as f64) * 96.0).round() as u32;
            on_progress(pct.min(96));
        }
    }

    drop(enc_stdin);
    let _ = decoder.wait();
    on_progress(98);

    let enc_status = encoder
        .wait()
        .map_err(|e| format!("Falha ao aguardar codificador FFmpeg: {e}"))?;
    let stderr_log = stderr_handle.join().unwrap_or_default();

    if !enc_status.success() {
        return Err(format!("Erro ao finalizar vídeo no FFmpeg:\n{stderr_log}"));
    }

    on_progress(100);
    Ok(())
}
