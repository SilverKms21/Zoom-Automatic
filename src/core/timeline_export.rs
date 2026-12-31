use crate::core::analyzer::VideoMetadata;
use crate::core::zoom_engine::{compute_crop_rect, interpolate_state, Easing, Keyframe, ZoomMode};
use std::fs;
use std::path::Path;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ExportFormat {
    Mp4,
    Fcpxml,
    Xml,
    Otio,
}

impl ExportFormat {
    pub fn from_index(idx: i32) -> Self {
        match idx {
            1 => Self::Fcpxml,
            2 => Self::Xml,
            3 => Self::Otio,
            _ => Self::Mp4,
        }
    }

    pub fn extension(self) -> &'static str {
        match self {
            Self::Mp4 => "mp4",
            Self::Fcpxml => "fcpxml",
            Self::Xml => "xml",
            Self::Otio => "otio",
        }
    }

    pub fn dot_extension(self) -> &'static str {
        match self {
            Self::Mp4 => ".mp4",
            Self::Fcpxml => ".fcpxml",
            Self::Xml => ".xml",
            Self::Otio => ".otio",
        }
    }

    pub fn is_timeline(self) -> bool {
        !matches!(self, Self::Mp4)
    }
}

#[derive(Debug, Clone, Copy)]
struct FrameKeyframe {
    frame: i64,
    scale: f64,
    eff_cx: f64,
    eff_cy: f64,
}

fn xml_escape(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for ch in s.chars() {
        match ch {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&apos;"),
            _ => out.push(ch),
        }
    }
    out
}

fn json_escape(s: &str) -> String {
    let mut out = String::with_capacity(s.len() + 2);
    for ch in s.chars() {
        match ch {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c if (c as u32) < 0x20 => out.push_str(&format!("\\u{:04x}", c as u32)),
            c => out.push(c),
        }
    }
    out
}

fn percent_encode_path(path: &str) -> String {
    let mut out = String::with_capacity(path.len() + 16);
    for byte in path.bytes() {
        match byte {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' | b'/' => {
                out.push(byte as char);
            }
            _ => {
                out.push('%');
                out.push_str(&format!("{byte:02X}"));
            }
        }
    }
    out
}

fn path_to_file_url(path: &str) -> String {
    let canonical = Path::new(path)
        .canonicalize()
        .map(|p| p.to_string_lossy().to_string())
        .unwrap_or_else(|_| path.to_string());
    let normalized = canonical.replace('\\', "/");
    let encoded = percent_encode_path(&normalized);
    if encoded.starts_with('/') {
        format!("file://{encoded}")
    } else {
        format!("file:///{encoded}")
    }
}

fn rational_time_base(fps: f64) -> (i64, i64, bool) {
    if (fps - 23.976).abs() < 0.05 {
        (24000, 1001, true)
    } else if (fps - 29.97).abs() < 0.05 {
        (30000, 1001, true)
    } else if (fps - 59.94).abs() < 0.05 {
        (60000, 1001, true)
    } else {
        let rounded = fps.round().max(1.0) as i64;
        (rounded, 1, false)
    }
}

fn frames_to_fcpxml_time(frames: i64, rate_num: i64, rate_den: i64) -> String {
    if frames <= 0 {
        "0s".to_string()
    } else {
        format!("{}/{rate_num}s", frames * rate_den)
    }
}

fn effective_center(
    width: u32,
    height: u32,
    scale: f64,
    anchor_x: f64,
    anchor_y: f64,
) -> (f64, f64) {
    let (x1, y1, crop_w, crop_h) = compute_crop_rect(width, height, scale, anchor_x, anchor_y);
    let eff_cx = (x1 as f64 + crop_w as f64 / 2.0) / width.max(1) as f64;
    let eff_cy = (y1 as f64 + crop_h as f64 / 2.0) / height.max(1) as f64;
    (eff_cx, eff_cy)
}

fn push_frame_kf(
    out: &mut Vec<FrameKeyframe>,
    frame: i64,
    state: (f64, f64, f64),
    width: u32,
    height: u32,
) {
    let (scale, ax, ay) = state;
    let (eff_cx, eff_cy) = effective_center(width, height, scale, ax, ay);
    out.push(FrameKeyframe {
        frame,
        scale,
        eff_cx,
        eff_cy,
    });
}

/// Converte os keyframes contínuos para keyframes alinhados a frames inteiros.
/// No modo Punch, emite (frame - 1) com o estado antigo e (frame) com o novo para corte seco.
/// No modo Smooth, amostra a curva ease-in-out em passos lineares compatíveis com NLEs.
fn build_frame_keyframes(
    keyframes: &[Keyframe],
    meta: &VideoMetadata,
    target_frames: i64,
) -> Vec<FrameKeyframe> {
    let fps = meta.fps.max(1.0);
    let mut out: Vec<FrameKeyframe> = Vec::new();

    let initial = keyframes
        .first()
        .map(|k| (k.scale, k.anchor_x, k.anchor_y))
        .unwrap_or((1.0, 0.5, 0.5));
    push_frame_kf(&mut out, 0, initial, meta.width, meta.height);

    for pair in keyframes.windows(2) {
        let curr = pair[0];
        let next = pair[1];
        let changed = (next.scale - curr.scale).abs() > 0.0005
            || (next.anchor_x - curr.anchor_x).abs() > 0.0005
            || (next.anchor_y - curr.anchor_y).abs() > 0.0005;
        if !changed {
            continue;
        }

        if next.easing == Easing::Hold {
            let cut_frame = ((next.time * fps).round() as i64).clamp(0, target_frames);
            let last_frame = out.last().map(|k| k.frame).unwrap_or(-1);
            if cut_frame - 1 > last_frame {
                push_frame_kf(
                    &mut out,
                    cut_frame - 1,
                    (curr.scale, curr.anchor_x, curr.anchor_y),
                    meta.width,
                    meta.height,
                );
            }
            let last_after = out.last().map(|k| k.frame).unwrap_or(-1);
            if cut_frame > last_after {
                push_frame_kf(
                    &mut out,
                    cut_frame,
                    (next.scale, next.anchor_x, next.anchor_y),
                    meta.width,
                    meta.height,
                );
            }
        } else {
            let start_f = ((curr.time * fps).round() as i64).clamp(0, target_frames);
            let end_f = ((next.time * fps).round() as i64).clamp(start_f, target_frames);
            let span_f = end_f - start_f;

            if span_f <= 0 {
                let last_frame = out.last().map(|k| k.frame).unwrap_or(-1);
                if end_f > last_frame {
                    push_frame_kf(
                        &mut out,
                        end_f,
                        (next.scale, next.anchor_x, next.anchor_y),
                        meta.width,
                        meta.height,
                    );
                }
            } else {
                let steps = span_f.min(8);
                for s in 0..=steps {
                    let f = start_f + (span_f * s) / steps;
                    let last_frame = out.last().map(|k| k.frame).unwrap_or(-1);
                    if f > last_frame {
                        let st = interpolate_state(keyframes, f as f64 / fps);
                        push_frame_kf(&mut out, f, st, meta.width, meta.height);
                    }
                }
            }
        }
    }

    if let Some(last) = out.last().copied() {
        if last.frame < target_frames {
            out.push(FrameKeyframe {
                frame: target_frames,
                ..last
            });
        }
    }

    out
}

pub fn export_timeline(
    format: ExportFormat,
    input_path: &str,
    output_path: &str,
    meta: &VideoMetadata,
    transitions: &[f64],
    keyframes: &[Keyframe],
    target_duration: f64,
    mode: ZoomMode,
) -> Result<(), String> {
    let content = match format {
        ExportFormat::Fcpxml => build_fcpxml(input_path, output_path, meta, keyframes, target_duration),
        ExportFormat::Xml => build_xmeml(input_path, output_path, meta, keyframes, target_duration),
        ExportFormat::Otio => build_otio(
            input_path,
            output_path,
            meta,
            transitions,
            keyframes,
            target_duration,
            mode,
        ),
        ExportFormat::Mp4 => return Err("Formato inválido para exportação de timeline.".to_string()),
    };

    fs::write(output_path, content)
        .map_err(|e| format!("Falha ao salvar arquivo {}: {e}", format.dot_extension()))
}

fn build_fcpxml(
    input_path: &str,
    output_path: &str,
    meta: &VideoMetadata,
    keyframes: &[Keyframe],
    target_duration: f64,
) -> String {
    let fps = meta.fps.max(1.0);
    let (rate_num, rate_den, _is_ntsc) = rational_time_base(fps);
    let exact_fps = rate_num as f64 / rate_den as f64;
    let target_frames = ((target_duration * exact_fps).round() as i64).max(1);
    let full_frames = ((meta.duration * exact_fps).round() as i64).max(target_frames);

    let frame_dur = format!("{rate_den}/{rate_num}s");
    let target_dur_str = frames_to_fcpxml_time(target_frames, rate_num, rate_den);
    let full_dur_str = frames_to_fcpxml_time(full_frames, rate_num, rate_den);

    let clip_name = Path::new(input_path)
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or("video");
    let project_name = Path::new(output_path)
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or("zoom_automatic");
    let media_url = path_to_file_url(input_path);
    let aspect = meta.width.max(1) as f64 / meta.height.max(1) as f64;

    let f_kfs = build_frame_keyframes(keyframes, meta, target_frames);
    let mut scale_kfs = String::new();
    let mut pos_kfs = String::new();

    for kf in &f_kfs {
        let t_str = frames_to_fcpxml_time(kf.frame, rate_num, rate_den);
        // FCPXML: posição em % da altura do quadro; eixo X+ para direita, eixo Y+ para cima.
        let pos_x = (0.5 - kf.eff_cx) * kf.scale * aspect * 100.0;
        let pos_y = (kf.eff_cy - 0.5) * kf.scale * 100.0;
        scale_kfs.push_str(&format!(
            "                                    <keyframe time=\"{t_str}\" value=\"{:.4} {:.4}\"/>\n",
            kf.scale, kf.scale
        ));
        pos_kfs.push_str(&format!(
            "                                    <keyframe time=\"{t_str}\" value=\"{pos_x:.4} {pos_y:.4}\"/>\n"
        ));
    }

    format!(
        concat!(
            "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n",
            "<!DOCTYPE fcpxml>\n",
            "<fcpxml version=\"1.10\">\n",
            "    <resources>\n",
            "        <format id=\"r1\" name=\"FFVideoFormatRateUndefined\" frameDuration=\"{frame_dur}\" width=\"{w}\" height=\"{h}\"/>\n",
            "        <asset id=\"r2\" name=\"{clip_name}\" start=\"0s\" duration=\"{full_dur_str}\" hasVideo=\"1\" hasAudio=\"1\" format=\"r1\">\n",
            "            <media-rep kind=\"original-media\" src=\"{media_url}\"/>\n",
            "        </asset>\n",
            "    </resources>\n",
            "    <library>\n",
            "        <event name=\"Zoom Automatic\">\n",
            "            <project name=\"{project_name}\">\n",
            "                <sequence format=\"r1\" duration=\"{target_dur_str}\" tcStart=\"0s\" tcFormat=\"NDF\">\n",
            "                    <spine>\n",
            "                        <asset-clip ref=\"r2\" name=\"{clip_name}\" offset=\"0s\" start=\"0s\" duration=\"{target_dur_str}\" format=\"r1\">\n",
            "                            <adjust-transform>\n",
            "                                <param name=\"scale\">\n",
            "                                    <keyframeAnimation>\n",
            "{scale_kfs}",
            "                                    </keyframeAnimation>\n",
            "                                </param>\n",
            "                                <param name=\"position\">\n",
            "                                    <keyframeAnimation>\n",
            "{pos_kfs}",
            "                                    </keyframeAnimation>\n",
            "                                </param>\n",
            "                            </adjust-transform>\n",
            "                        </asset-clip>\n",
            "                    </spine>\n",
            "                </sequence>\n",
            "            </project>\n",
            "        </event>\n",
            "    </library>\n",
            "</fcpxml>\n"
        ),
        frame_dur = frame_dur,
        w = meta.width,
        h = meta.height,
        clip_name = xml_escape(clip_name),
        project_name = xml_escape(project_name),
        full_dur_str = full_dur_str,
        target_dur_str = target_dur_str,
        media_url = xml_escape(&media_url),
        scale_kfs = scale_kfs,
        pos_kfs = pos_kfs,
    )
}

fn build_xmeml(
    input_path: &str,
    output_path: &str,
    meta: &VideoMetadata,
    keyframes: &[Keyframe],
    target_duration: f64,
) -> String {
    let fps = meta.fps.max(1.0);
    let (rate_num, rate_den, is_ntsc) = rational_time_base(fps);
    let timebase = (rate_num / rate_den.max(1)).max(1);
    let ntsc_str = if is_ntsc { "TRUE" } else { "FALSE" };
    let exact_fps = rate_num as f64 / rate_den as f64;
    let target_frames = ((target_duration * exact_fps).round() as i64).max(1);
    let full_frames = ((meta.duration * exact_fps).round() as i64).max(target_frames);

    let file_name = Path::new(input_path)
        .file_name()
        .and_then(|s| s.to_str())
        .unwrap_or("video.mp4");
    let clip_name = Path::new(input_path)
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or("video");
    let seq_name = Path::new(output_path)
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or("zoom_automatic");
    let media_url = path_to_file_url(input_path);

    let f_kfs = build_frame_keyframes(keyframes, meta, target_frames);
    let first_scale_pct = f_kfs.first().map(|k| k.scale * 100.0).unwrap_or(100.0);
    let first_horiz = f_kfs
        .first()
        .map(|k| (0.5 - k.eff_cx) * k.scale)
        .unwrap_or(0.0);
    let first_vert = f_kfs
        .first()
        .map(|k| (0.5 - k.eff_cy) * k.scale)
        .unwrap_or(0.0);

    let mut scale_kfs = String::new();
    let mut center_kfs = String::new();
    for kf in &f_kfs {
        let scale_pct = kf.scale * 100.0;
        let horiz = (0.5 - kf.eff_cx) * kf.scale;
        let vert = (0.5 - kf.eff_cy) * kf.scale;
        scale_kfs.push_str(&format!(
            "                            <keyframe>\n                                <when>{}</when>\n                                <value>{scale_pct:.4}</value>\n                            </keyframe>\n",
            kf.frame
        ));
        center_kfs.push_str(&format!(
            "                            <keyframe>\n                                <when>{}</when>\n                                <value>\n                                    <horiz>{horiz:.5}</horiz>\n                                    <vert>{vert:.5}</vert>\n                                </value>\n                            </keyframe>\n",
            kf.frame
        ));
    }

    format!(
        concat!(
            "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n",
            "<!DOCTYPE xmeml>\n",
            "<xmeml version=\"4\">\n",
            "    <sequence id=\"sequence-1\">\n",
            "        <name>{seq_name}</name>\n",
            "        <duration>{target_frames}</duration>\n",
            "        <rate>\n",
            "            <timebase>{timebase}</timebase>\n",
            "            <ntsc>{ntsc_str}</ntsc>\n",
            "        </rate>\n",
            "        <timecode>\n",
            "            <rate>\n",
            "                <timebase>{timebase}</timebase>\n",
            "                <ntsc>{ntsc_str}</ntsc>\n",
            "            </rate>\n",
            "            <string>00:00:00:00</string>\n",
            "            <frame>0</frame>\n",
            "            <displayformat>NDF</displayformat>\n",
            "        </timecode>\n",
            "        <media>\n",
            "            <video>\n",
            "                <format>\n",
            "                    <samplecharacteristics>\n",
            "                        <rate>\n",
            "                            <timebase>{timebase}</timebase>\n",
            "                            <ntsc>{ntsc_str}</ntsc>\n",
            "                        </rate>\n",
            "                        <width>{w}</width>\n",
            "                        <height>{h}</height>\n",
            "                    </samplecharacteristics>\n",
            "                </format>\n",
            "                <track>\n",
            "                    <clipitem id=\"clipitem-1\">\n",
            "                        <name>{clip_name}</name>\n",
            "                        <duration>{target_frames}</duration>\n",
            "                        <rate>\n",
            "                            <timebase>{timebase}</timebase>\n",
            "                            <ntsc>{ntsc_str}</ntsc>\n",
            "                        </rate>\n",
            "                        <start>0</start>\n",
            "                        <end>{target_frames}</end>\n",
            "                        <in>0</in>\n",
            "                        <out>{target_frames}</out>\n",
            "                        <file id=\"file-1\">\n",
            "                            <name>{file_name}</name>\n",
            "                            <pathurl>{media_url}</pathurl>\n",
            "                            <rate>\n",
            "                                <timebase>{timebase}</timebase>\n",
            "                                <ntsc>{ntsc_str}</ntsc>\n",
            "                            </rate>\n",
            "                            <duration>{full_frames}</duration>\n",
            "                            <media>\n",
            "                                <video>\n",
            "                                    <samplecharacteristics>\n",
            "                                        <rate>\n",
            "                                            <timebase>{timebase}</timebase>\n",
            "                                            <ntsc>{ntsc_str}</ntsc>\n",
            "                                        </rate>\n",
            "                                        <width>{w}</width>\n",
            "                                        <height>{h}</height>\n",
            "                                    </samplecharacteristics>\n",
            "                                </video>\n",
            "                                <audio>\n",
            "                                    <samplecharacteristics>\n",
            "                                        <depth>16</depth>\n",
            "                                        <samplerate>48000</samplerate>\n",
            "                                    </samplecharacteristics>\n",
            "                                    <channelcount>2</channelcount>\n",
            "                                </audio>\n",
            "                            </media>\n",
            "                        </file>\n",
            "                        <filter>\n",
            "                            <effect>\n",
            "                                <name>Basic Motion</name>\n",
            "                                <effectid>basic</effectid>\n",
            "                                <effectcategory>motion</effectcategory>\n",
            "                                <effecttype>motion</effecttype>\n",
            "                                <mediatype>video</mediatype>\n",
            "                                <parameter authoringApp=\"PremierePro\">\n",
            "                                    <parameterid>scale</parameterid>\n",
            "                                    <name>Scale</name>\n",
            "                                    <valuemin>0</valuemin>\n",
            "                                    <valuemax>1000</valuemax>\n",
            "                                    <value>{first_scale_pct:.4}</value>\n",
            "{scale_kfs}",
            "                                </parameter>\n",
            "                                <parameter authoringApp=\"PremierePro\">\n",
            "                                    <parameterid>center</parameterid>\n",
            "                                    <name>Center</name>\n",
            "                                    <value>\n",
            "                                        <horiz>{first_horiz:.5}</horiz>\n",
            "                                        <vert>{first_vert:.5}</vert>\n",
            "                                    </value>\n",
            "{center_kfs}",
            "                                </parameter>\n",
            "                            </effect>\n",
            "                        </filter>\n",
            "                    </clipitem>\n",
            "                </track>\n",
            "            </video>\n",
            "            <audio>\n",
            "                <track>\n",
            "                    <clipitem id=\"clipitem-audio-1\">\n",
            "                        <name>{clip_name}</name>\n",
            "                        <duration>{target_frames}</duration>\n",
            "                        <rate>\n",
            "                            <timebase>{timebase}</timebase>\n",
            "                            <ntsc>{ntsc_str}</ntsc>\n",
            "                        </rate>\n",
            "                        <start>0</start>\n",
            "                        <end>{target_frames}</end>\n",
            "                        <in>0</in>\n",
            "                        <out>{target_frames}</out>\n",
            "                        <file id=\"file-1\"/>\n",
            "                        <sourcetrack>\n",
            "                            <mediatype>audio</mediatype>\n",
            "                            <trackindex>1</trackindex>\n",
            "                        </sourcetrack>\n",
            "                    </clipitem>\n",
            "                </track>\n",
            "            </audio>\n",
            "        </media>\n",
            "    </sequence>\n",
            "</xmeml>\n"
        ),
        seq_name = xml_escape(seq_name),
        clip_name = xml_escape(clip_name),
        file_name = xml_escape(file_name),
        media_url = xml_escape(&media_url),
        target_frames = target_frames,
        full_frames = full_frames,
        timebase = timebase,
        ntsc_str = ntsc_str,
        w = meta.width,
        h = meta.height,
        first_scale_pct = first_scale_pct,
        first_horiz = first_horiz,
        first_vert = first_vert,
        scale_kfs = scale_kfs,
        center_kfs = center_kfs,
    )
}

fn build_otio(
    input_path: &str,
    output_path: &str,
    meta: &VideoMetadata,
    transitions: &[f64],
    keyframes: &[Keyframe],
    target_duration: f64,
    mode: ZoomMode,
) -> String {
    let fps = meta.fps.max(1.0);
    let target_frames = ((target_duration * fps).round() as i64).max(1);
    let full_frames = ((meta.duration * fps).round() as i64).max(target_frames);

    let timeline_name = Path::new(output_path)
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or("zoom_automatic");
    let clip_base = Path::new(input_path)
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or("video");
    let media_url = path_to_file_url(input_path);
    let mode_str = match mode {
        ZoomMode::Punch => "punch",
        ZoomMode::Smooth => "smooth",
    };

    // Pontos de corte em frames únicos para dividir a faixa de vídeo em clipes segmentados
    let mut cuts: Vec<i64> = vec![0];
    for &t in transitions {
        let f = (t * fps).round() as i64;
        if f > 0 && f < target_frames {
            cuts.push(f);
        }
    }
    cuts.sort_unstable();
    cuts.dedup();
    cuts.push(target_frames);

    let mut video_clips = Vec::new();
    let mut markers = Vec::new();

    for (idx, win) in cuts.windows(2).enumerate() {
        let seg_start = win[0];
        let seg_end = win[1];
        let seg_dur = seg_end - seg_start;
        if seg_dur <= 0 {
            continue;
        }

        let sample_t = ((seg_start as f64 + 0.5) / fps).min(target_duration);
        let (scale, ax, ay) = interpolate_state(keyframes, sample_t);
        let (crop_x, crop_y, crop_w, crop_h) =
            compute_crop_rect(meta.width, meta.height, scale, ax, ay);

        if seg_start > 0 {
            let is_zoom = scale > 1.001;
            let color = if is_zoom { "GREEN" } else { "BLUE" };
            let m_name = if is_zoom {
                format!("Zoom {scale:.2}x")
            } else {
                "Wide 1.00x".to_string()
            };
            markers.push(format!(
                concat!(
                    "        {{\n",
                    "          \"OTIO_SCHEMA\": \"Marker.2\",\n",
                    "          \"name\": \"{m_name}\",\n",
                    "          \"color\": \"{color}\",\n",
                    "          \"marked_range\": {{\n",
                    "            \"OTIO_SCHEMA\": \"TimeRange.1\",\n",
                    "            \"start_time\": {{ \"OTIO_SCHEMA\": \"RationalTime.1\", \"rate\": {fps:.6}, \"value\": {seg_start}.0 }},\n",
                    "            \"duration\": {{ \"OTIO_SCHEMA\": \"RationalTime.1\", \"rate\": {fps:.6}, \"value\": 0.0 }}\n",
                    "          }},\n",
                    "          \"metadata\": {{ \"zoom_automatic\": {{ \"scale\": {scale:.4}, \"anchor_x\": {ax:.4}, \"anchor_y\": {ay:.4} }} }}\n",
                    "        }}"
                ),
                m_name = json_escape(&m_name),
                color = color,
                fps = fps,
                seg_start = seg_start,
                scale = scale,
                ax = ax,
                ay = ay,
            ));
        }

        let seg_name = format!("{clip_base}_seg_{:02}", idx + 1);
        video_clips.push(format!(
            concat!(
                "        {{\n",
                "          \"OTIO_SCHEMA\": \"Clip.2\",\n",
                "          \"name\": \"{seg_name}\",\n",
                "          \"source_range\": {{\n",
                "            \"OTIO_SCHEMA\": \"TimeRange.1\",\n",
                "            \"start_time\": {{ \"OTIO_SCHEMA\": \"RationalTime.1\", \"rate\": {fps:.6}, \"value\": {seg_start}.0 }},\n",
                "            \"duration\": {{ \"OTIO_SCHEMA\": \"RationalTime.1\", \"rate\": {fps:.6}, \"value\": {seg_dur}.0 }}\n",
                "          }},\n",
                "          \"media_references\": {{\n",
                "            \"DEFAULT_MEDIA\": {{\n",
                "              \"OTIO_SCHEMA\": \"ExternalReference.1\",\n",
                "              \"target_url\": \"{media_url}\",\n",
                "              \"available_range\": {{\n",
                "                \"OTIO_SCHEMA\": \"TimeRange.1\",\n",
                "                \"start_time\": {{ \"OTIO_SCHEMA\": \"RationalTime.1\", \"rate\": {fps:.6}, \"value\": 0.0 }},\n",
                "                \"duration\": {{ \"OTIO_SCHEMA\": \"RationalTime.1\", \"rate\": {fps:.6}, \"value\": {full_frames}.0 }}\n",
                "              }},\n",
                "              \"metadata\": {{}}\n",
                "            }}\n",
                "          }},\n",
                "          \"active_media_reference_key\": \"DEFAULT_MEDIA\",\n",
                "          \"effects\": [\n",
                "            {{\n",
                "              \"OTIO_SCHEMA\": \"Effect.1\",\n",
                "              \"name\": \"Zoom Transform\",\n",
                "              \"effect_name\": \"ZoomAutomaticTransform\",\n",
                "              \"metadata\": {{\n",
                "                \"zoom_automatic\": {{\n",
                "                  \"scale\": {scale:.4},\n",
                "                  \"anchor_x\": {ax:.4},\n",
                "                  \"anchor_y\": {ay:.4},\n",
                "                  \"crop_x\": {crop_x},\n",
                "                  \"crop_y\": {crop_y},\n",
                "                  \"crop_w\": {crop_w},\n",
                "                  \"crop_h\": {crop_h}\n",
                "                }}\n",
                "              }}\n",
                "            }}\n",
                "          ],\n",
                "          \"markers\": [],\n",
                "          \"metadata\": {{}}\n",
                "        }}"
            ),
            seg_name = json_escape(&seg_name),
            fps = fps,
            seg_start = seg_start,
            seg_dur = seg_dur,
            media_url = json_escape(&media_url),
            full_frames = full_frames,
            scale = scale,
            ax = ax,
            ay = ay,
            crop_x = crop_x,
            crop_y = crop_y,
            crop_w = crop_w,
            crop_h = crop_h,
        ));
    }

    let mut kf_json = Vec::with_capacity(keyframes.len());
    for kf in keyframes {
        let frame = ((kf.time * fps).round() as i64).clamp(0, target_frames);
        let easing = match kf.easing {
            Easing::Hold => "hold",
            Easing::EaseInOut => "ease_in_out",
        };
        kf_json.push(format!(
            "        {{ \"time\": {:.3}, \"frame\": {frame}, \"scale\": {:.4}, \"anchor_x\": {:.4}, \"anchor_y\": {:.4}, \"easing\": \"{easing}\" }}",
            kf.time, kf.scale, kf.anchor_x, kf.anchor_y
        ));
    }

    let clips_joined = video_clips.join(",\n");
    let markers_joined = markers.join(",\n");
    let kfs_joined = kf_json.join(",\n");

    format!(
        concat!(
            "{{\n",
            "  \"OTIO_SCHEMA\": \"Timeline.1\",\n",
            "  \"name\": \"{timeline_name}\",\n",
            "  \"global_start_time\": {{ \"OTIO_SCHEMA\": \"RationalTime.1\", \"rate\": {fps:.6}, \"value\": 0.0 }},\n",
            "  \"tracks\": {{\n",
            "    \"OTIO_SCHEMA\": \"Stack.1\",\n",
            "    \"name\": \"tracks\",\n",
            "    \"source_range\": null,\n",
            "    \"effects\": [],\n",
            "    \"markers\": [],\n",
            "    \"children\": [\n",
            "      {{\n",
            "        \"OTIO_SCHEMA\": \"Track.1\",\n",
            "        \"name\": \"Video\",\n",
            "        \"kind\": \"Video\",\n",
            "        \"source_range\": null,\n",
            "        \"effects\": [],\n",
            "        \"markers\": [\n",
            "{markers_joined}\n",
            "        ],\n",
            "        \"children\": [\n",
            "{clips_joined}\n",
            "        ]\n",
            "      }},\n",
            "      {{\n",
            "        \"OTIO_SCHEMA\": \"Track.1\",\n",
            "        \"name\": \"Audio\",\n",
            "        \"kind\": \"Audio\",\n",
            "        \"source_range\": null,\n",
            "        \"effects\": [],\n",
            "        \"markers\": [],\n",
            "        \"children\": [\n",
            "          {{\n",
            "            \"OTIO_SCHEMA\": \"Clip.2\",\n",
            "            \"name\": \"{clip_base}\",\n",
            "            \"source_range\": {{\n",
            "              \"OTIO_SCHEMA\": \"TimeRange.1\",\n",
            "              \"start_time\": {{ \"OTIO_SCHEMA\": \"RationalTime.1\", \"rate\": {fps:.6}, \"value\": 0.0 }},\n",
            "              \"duration\": {{ \"OTIO_SCHEMA\": \"RationalTime.1\", \"rate\": {fps:.6}, \"value\": {target_frames}.0 }}\n",
            "            }},\n",
            "            \"media_references\": {{\n",
            "              \"DEFAULT_MEDIA\": {{\n",
            "                \"OTIO_SCHEMA\": \"ExternalReference.1\",\n",
            "                \"target_url\": \"{media_url}\",\n",
            "                \"available_range\": {{\n",
            "                  \"OTIO_SCHEMA\": \"TimeRange.1\",\n",
            "                  \"start_time\": {{ \"OTIO_SCHEMA\": \"RationalTime.1\", \"rate\": {fps:.6}, \"value\": 0.0 }},\n",
            "                  \"duration\": {{ \"OTIO_SCHEMA\": \"RationalTime.1\", \"rate\": {fps:.6}, \"value\": {full_frames}.0 }}\n",
            "                }},\n",
            "                \"metadata\": {{}}\n",
            "              }}\n",
            "            }},\n",
            "            \"active_media_reference_key\": \"DEFAULT_MEDIA\",\n",
            "            \"effects\": [],\n",
            "            \"markers\": [],\n",
            "            \"metadata\": {{}}\n",
            "          }}\n",
            "        ]\n",
            "      }}\n",
            "    ]\n",
            "  }},\n",
            "  \"metadata\": {{\n",
            "    \"zoom_automatic\": {{\n",
            "      \"version\": \"2.0.0\",\n",
            "      \"mode\": \"{mode_str}\",\n",
            "      \"width\": {w},\n",
            "      \"height\": {h},\n",
            "      \"fps\": {fps:.6},\n",
            "      \"keyframes\": [\n",
            "{kfs_joined}\n",
            "      ]\n",
            "    }}\n",
            "  }}\n",
            "}}\n"
        ),
        timeline_name = json_escape(timeline_name),
        clip_base = json_escape(clip_base),
        media_url = json_escape(&media_url),
        fps = fps,
        target_frames = target_frames,
        full_frames = full_frames,
        markers_joined = markers_joined,
        clips_joined = clips_joined,
        mode_str = mode_str,
        w = meta.width,
        h = meta.height,
        kfs_joined = kfs_joined,
    )
}
