use crate::core::analyzer::{FaceDetector, VideoMetadata};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ZoomMode {
    Punch,
    Smooth,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Easing {
    Hold,
    EaseInOut,
}

#[derive(Debug, Clone, Copy)]
pub struct Keyframe {
    pub time: f64,
    pub scale: f64,
    pub anchor_x: f64,
    pub anchor_y: f64,
    pub easing: Easing,
}

pub fn build_zoom_keyframes(
    video_path: &str,
    meta: &VideoMetadata,
    transitions: &[f64],
    clip_duration: f64,
    zoom_scale: f64,
    mode: ZoomMode,
    face_tracking: bool,
    ramp_duration: f64,
) -> (Vec<Keyframe>, bool) {
    let mut keyframes: Vec<Keyframe> = Vec::new();
    let mut zoomed_in = false;

    let mut detector = if face_tracking {
        Some(FaceDetector::load())
    } else {
        None
    };
    let has_face_model = detector.as_ref().is_some_and(FaceDetector::has_model);

    for (idx, &t) in transitions.iter().enumerate() {
        if t >= clip_duration {
            break;
        }
        if idx > 0 {
            zoomed_in = !zoomed_in;
        }

        let target_scale = if zoomed_in { zoom_scale } else { 1.0 };
        let (anchor_x, anchor_y) = if zoomed_in {
            if let Some(det) = detector.as_mut() {
                det.detect_anchor(video_path, t + 0.1, meta.width, meta.height)
            } else {
                (0.5, 0.5)
            }
        } else {
            (0.5, 0.5)
        };

        if mode == ZoomMode::Punch || idx == 0 {
            if idx > 0 {
                if let Some(prev) = keyframes.last().copied() {
                    let hold_t = ((t - 0.001) * 1000.0).round() / 1000.0;
                    if hold_t > prev.time {
                        keyframes.push(Keyframe {
                            time: hold_t,
                            scale: prev.scale,
                            anchor_x: prev.anchor_x,
                            anchor_y: prev.anchor_y,
                            easing: Easing::Hold,
                        });
                    }
                }
            }
            keyframes.push(Keyframe {
                time: t,
                scale: target_scale,
                anchor_x,
                anchor_y,
                easing: Easing::Hold,
            });
        } else {
            let ramp_start = ((t - ramp_duration).max(0.0) * 1000.0).round() / 1000.0;
            if let Some(prev) = keyframes.last().copied() {
                if ramp_start > prev.time {
                    keyframes.push(Keyframe {
                        time: ramp_start,
                        scale: prev.scale,
                        anchor_x: prev.anchor_x,
                        anchor_y: prev.anchor_y,
                        easing: Easing::EaseInOut,
                    });
                }
            }
            keyframes.push(Keyframe {
                time: t,
                scale: target_scale,
                anchor_x,
                anchor_y,
                easing: Easing::EaseInOut,
            });
        }
    }

    (keyframes, has_face_model)
}

pub fn interpolate_state(keyframes: &[Keyframe], current_time: f64) -> (f64, f64, f64) {
    let Some(first) = keyframes.first() else {
        return (1.0, 0.5, 0.5);
    };
    if current_time <= first.time {
        return (first.scale, first.anchor_x, first.anchor_y);
    }
    let last = keyframes.last().unwrap();
    if current_time >= last.time {
        return (last.scale, last.anchor_x, last.anchor_y);
    }

    for pair in keyframes.windows(2) {
        let curr = pair[0];
        let next = pair[1];
        if current_time >= curr.time && current_time < next.time {
            if next.easing == Easing::Hold {
                return (curr.scale, curr.anchor_x, curr.anchor_y);
            }
            let span = next.time - curr.time;
            let t = if span > 0.0 {
                (current_time - curr.time) / span
            } else {
                1.0
            };
            let smooth_t = t * t * (3.0 - 2.0 * t);

            let scale = curr.scale + (next.scale - curr.scale) * smooth_t;
            let ax = curr.anchor_x + (next.anchor_x - curr.anchor_x) * smooth_t;
            let ay = curr.anchor_y + (next.anchor_y - curr.anchor_y) * smooth_t;
            return (scale, ax, ay);
        }
    }

    (last.scale, last.anchor_x, last.anchor_y)
}

pub fn compute_crop_rect(
    width: u32,
    height: u32,
    scale: f64,
    anchor_x: f64,
    anchor_y: f64,
) -> (u32, u32, u32, u32) {
    if scale <= 1.001 {
        return (0, 0, width, height);
    }

    let crop_w = ((width as f64 / scale).round() as u32).clamp(2, width);
    let crop_h = ((height as f64 / scale).round() as u32).clamp(2, height);

    let cx = anchor_x * width as f64;
    let cy = anchor_y * height as f64;

    let max_x = (width - crop_w) as i64;
    let max_y = (height - crop_h) as i64;

    let x1 = ((cx - crop_w as f64 / 2.0).round() as i64).clamp(0, max_x) as u32;
    let y1 = ((cy - crop_h as f64 / 2.0).round() as i64).clamp(0, max_y) as u32;

    (x1, y1, crop_w, crop_h)
}
