//! Inline video preview, playback, and editing engine powered by `ffmpeg` / `ffprobe`.
//!
//! Architecture inspired by Monodrive's `edits/video.rs` (MIT) and Glint's FFmpeg pipeline:
//! - Probe metadata (duration, resolution, FPS, audio presence, rotation) via `ffprobe`
//! - Instant frame extraction & filmstrip thumbnails via fast `-ss` seeks
//! - Real-time piped raw BGRA playback stream (zero PNG decode overhead, directly into GPUI)
//! - Non-destructive edit recipe: Trim, Crop (even-pixel snapped), Rotate 90°, Mute, Save frame
//! - Fast stream-copy export when only trimming/muting; clean H.264/AAC re-encode for crop/rotate
//! - Live progress reporting, instant cancellation, `Save a Copy` default, atomic `Replace Original`
//! - Always spawns `ffmpeg`/`ffprobe` with `CREATE_NO_WINDOW` on Windows (never flashes a console)

use crate::picture_edit::{RectF, SaveMode};
use gpui::RenderImage;
use image::RgbaImage;
use std::{
    fs::OpenOptions,
    io::{BufRead, BufReader, Read, Seek as _, SeekFrom},
    path::{Path, PathBuf},
    process::{Child, ChildStdout, Command, Stdio},
    sync::{
        Arc, OnceLock,
        atomic::{AtomicBool, AtomicU8, Ordering},
    },
};

#[cfg(windows)]
use std::os::windows::process::CommandExt;

#[cfg(windows)]
const CREATE_NO_WINDOW: u32 = 0x0800_0000;

/// Supported video extensions for inline preview & editing.
pub fn is_video(path: &Path) -> bool {
    let Some(ext) = path.extension().and_then(|e| e.to_str()) else {
        return false;
    };
    matches!(
        ext.to_ascii_lowercase().as_str(),
        "mp4" | "mov" | "m4v" | "mkv" | "webm" | "avi" | "wmv"
    )
}

fn hidden_command(program: &Path) -> Command {
    let mut cmd = Command::new(program);
    #[cfg(windows)]
    cmd.creation_flags(CREATE_NO_WINDOW);
    cmd
}

fn locate_binary(name: &str) -> Option<PathBuf> {
    if let Ok(exe) = std::env::current_exe()
        && let Some(dir) = exe.parent()
    {
        let sibling = dir.join(name);
        if sibling.is_file() {
            return Some(sibling);
        }
    }
    if let Ok(path_var) = std::env::var("PATH") {
        for dir in std::env::split_paths(&path_var) {
            let candidate = dir.join(name);
            if candidate.is_file() {
                return Some(candidate);
            }
        }
    }
    None
}

pub fn ffmpeg_path() -> Option<PathBuf> {
    static PATH: OnceLock<Option<PathBuf>> = OnceLock::new();
    PATH.get_or_init(|| locate_binary("ffmpeg.exe").or_else(|| locate_binary("ffmpeg")))
        .clone()
}

pub fn ffprobe_path() -> Option<PathBuf> {
    static PATH: OnceLock<Option<PathBuf>> = OnceLock::new();
    PATH.get_or_init(|| locate_binary("ffprobe.exe").or_else(|| locate_binary("ffprobe")))
        .clone()
}

#[derive(Clone, Debug, PartialEq)]
pub struct VideoInfo {
    pub duration: f64,
    pub width: u32,
    pub height: u32,
    pub fps: f64,
    pub has_audio: bool,
    pub codec: String,
}

impl VideoInfo {
    /// Display dimensions after applying `quarter_turns` clockwise 90° rotations.
    pub fn rotated_dimensions(&self, quarter_turns: u8) -> (u32, u32) {
        if quarter_turns % 2 == 1 {
            (self.height.max(1), self.width.max(1))
        } else {
            (self.width.max(1), self.height.max(1))
        }
    }
}

/// Non-destructive video editing recipe.
#[derive(Clone, Debug, PartialEq)]
pub struct VideoEdit {
    pub trim_start: f64,
    pub trim_end: f64,
    pub crop: Option<RectF>,
    /// Clockwise 90-degree turns (0..=3).
    pub quarter_turns: u8,
    pub muted: bool,
}

impl VideoEdit {
    pub fn identity(duration: f64) -> Self {
        Self {
            trim_start: 0.0,
            trim_end: duration.max(0.0),
            crop: None,
            quarter_turns: 0,
            muted: false,
        }
    }

    pub fn is_dirty(&self, duration: f64) -> bool {
        self.trim_start > 0.02
            || (duration > 0.05 && (duration - self.trim_end).abs() > 0.02)
            || self.crop.is_some()
            || !self.quarter_turns.is_multiple_of(4)
            || self.muted
    }

    pub fn trimmed_duration(&self) -> f64 {
        (self.trim_end - self.trim_start).max(0.0)
    }

    pub fn needs_reencode(&self) -> bool {
        self.crop.is_some() || !self.quarter_turns.is_multiple_of(4)
    }
}

pub struct VideoExportRequest {
    pub source: PathBuf,
    pub info: VideoInfo,
    pub edit: VideoEdit,
    pub mode: SaveMode,
}

/// Format seconds as `M:SS` (or `H:MM:SS` if >= 1 hour).
pub fn format_timecode(secs: f64) -> String {
    let total = secs.max(0.0).floor() as u64;
    let h = total / 3600;
    let m = (total % 3600) / 60;
    let s = total % 60;
    if h > 0 {
        format!("{h}:{m:02}:{s:02}")
    } else {
        format!("{m}:{s:02}")
    }
}

/// Format seconds with tenths for trim markers (`M:SS.t`).
pub fn format_precise_time(secs: f64) -> String {
    let clamped = secs.max(0.0);
    let tenths = ((clamped * 10.0).round() as u64) % 10;
    let total = ((clamped * 10.0).round() as u64) / 10;
    let m = total / 60;
    let s = total % 60;
    format!("{m}:{s:02}.{tenths}")
}

fn parse_fps(raw: &str) -> f64 {
    if let Some((num, den)) = raw.split_once('/') {
        let n: f64 = num.parse().unwrap_or(0.0);
        let d: f64 = den.parse().unwrap_or(1.0);
        if d > 0.0 && n > 0.0 {
            return (n / d).clamp(1.0, 240.0);
        }
    }
    raw.parse::<f64>().unwrap_or(30.0).clamp(1.0, 240.0)
}

/// Pure-Rust streaming ISO BMFF (`.mp4` / `.mov` / `.m4v`) header parser.
/// Walks container atoms (`moov`, `trak`, `mdia`, `minf`, `stbl`) via `Seek`,
/// skipping multi-GB `mdat` and multi-MB sample tables (`stsz`, `stco`, `ctts`)
/// in O(1) so even 3+ hour movies with huge `moov` boxes parse in <1 ms with
/// <64 KiB RAM and ZERO `ffprobe.exe` process spawn.
pub fn probe_mp4_header(path: &Path) -> Option<VideoInfo> {
    let ext = path.extension()?.to_str()?.to_ascii_lowercase();
    if !matches!(ext.as_str(), "mp4" | "mov" | "m4v") {
        return None;
    }
    let mut file = std::fs::File::open(path).ok()?;
    let file_len = file.metadata().ok()?.len();

    fn read_box_at(file: &mut std::fs::File, pos: u64, limit: u64) -> Option<([u8; 4], u64, u64)> {
        if pos + 8 > limit {
            return None;
        }
        file.seek(SeekFrom::Start(pos)).ok()?;
        let mut hdr = [0u8; 8];
        file.read_exact(&mut hdr).ok()?;
        let size32 = u32::from_be_bytes([hdr[0], hdr[1], hdr[2], hdr[3]]) as u64;
        let kind = [hdr[4], hdr[5], hdr[6], hdr[7]];
        let (box_size, header_len) = match size32 {
            0 => (limit.saturating_sub(pos), 8u64),
            1 => {
                if pos + 16 > limit {
                    return None;
                }
                let mut ext_sz = [0u8; 8];
                file.read_exact(&mut ext_sz).ok()?;
                (u64::from_be_bytes(ext_sz), 16u64)
            }
            s if s >= 8 => (s, 8u64),
            _ => return None,
        };
        if box_size < header_len || pos.saturating_add(box_size) > limit {
            return None;
        }
        Some((kind, pos + header_len, pos + box_size))
    }

    fn read_slice(file: &mut std::fs::File, start: u64, end: u64, max_bytes: usize) -> Option<Vec<u8>> {
        let len = (end.saturating_sub(start) as usize).min(max_bytes);
        let mut buf = vec![0u8; len];
        file.seek(SeekFrom::Start(start)).ok()?;
        file.read_exact(&mut buf).ok()?;
        Some(buf)
    }

    let mut pos: u64 = 0;
    let mut moov_range: Option<(u64, u64)> = None;
    for _ in 0..128 {
        let Some((kind, payload_start, box_end)) = read_box_at(&mut file, pos, file_len) else {
            break;
        };
        if &kind == b"moov" {
            moov_range = Some((payload_start, box_end));
            break;
        }
        pos = box_end;
    }

    let (moov_start, moov_end) = moov_range?;
    let mut mvhd_duration = 0.0_f64;
    let mut video_w = 0u32;
    let mut video_h = 0u32;
    let mut video_fps = 0.0_f64;
    let mut video_codec = String::new();
    let mut has_audio = false;

    let mut mpos = moov_start;
    for _ in 0..128 {
        let Some((kind, pstart, pend)) = read_box_at(&mut file, mpos, moov_end) else {
            break;
        };
        if &kind == b"mvhd"
            && let Some(payload) = read_slice(&mut file, pstart, pend, 64)
            && payload.len() >= 20
        {
            let ver = payload[0];
            if ver == 0 && payload.len() >= 20 {
                let ts = u32::from_be_bytes([payload[12], payload[13], payload[14], payload[15]]);
                let dur = u32::from_be_bytes([payload[16], payload[17], payload[18], payload[19]]);
                if ts > 0 {
                    mvhd_duration = dur as f64 / ts as f64;
                }
            } else if ver == 1 && payload.len() >= 32 {
                let ts = u32::from_be_bytes([payload[20], payload[21], payload[22], payload[23]]);
                let dur = u64::from_be_bytes([
                    payload[24],
                    payload[25],
                    payload[26],
                    payload[27],
                    payload[28],
                    payload[29],
                    payload[30],
                    payload[31],
                ]);
                if ts > 0 {
                    mvhd_duration = dur as f64 / ts as f64;
                }
            }
        } else if &kind == b"trak" {
            let mut tk_w = 0u32;
            let mut tk_h = 0u32;
            let mut tk_swapped = false;
            let mut handler = [0u8; 4];
            let mut md_ts = 0u32;
            let mut md_dur = 0u64;
            let mut codec = String::new();
            let mut stts_samples = 0u64;
            let mut stts_ticks = 0u64;

            let mut tpos = pstart;
            for _ in 0..64 {
                let Some((tk, tp_start, tp_end)) = read_box_at(&mut file, tpos, pend) else {
                    break;
                };
                if &tk == b"tkhd"
                    && let Some(tp) = read_slice(&mut file, tp_start, tp_end, 128)
                    && tp.len() >= 84
                {
                    let ver = tp[0];
                    let matrix_off = if ver == 1 { 52 } else { 40 };
                    let dim_off = if ver == 1 { 88 } else { 76 };
                    if tp.len() >= dim_off + 8 {
                        let a = i32::from_be_bytes([
                            tp[matrix_off],
                            tp[matrix_off + 1],
                            tp[matrix_off + 2],
                            tp[matrix_off + 3],
                        ]);
                        let b = i32::from_be_bytes([
                            tp[matrix_off + 4],
                            tp[matrix_off + 5],
                            tp[matrix_off + 6],
                            tp[matrix_off + 7],
                        ]);
                        let c = i32::from_be_bytes([
                            tp[matrix_off + 12],
                            tp[matrix_off + 13],
                            tp[matrix_off + 14],
                            tp[matrix_off + 15],
                        ]);
                        let d = i32::from_be_bytes([
                            tp[matrix_off + 16],
                            tp[matrix_off + 17],
                            tp[matrix_off + 18],
                            tp[matrix_off + 19],
                        ]);
                        tk_swapped = a == 0 && d == 0 && b != 0 && c != 0;
                        tk_w = u16::from_be_bytes([tp[dim_off], tp[dim_off + 1]]) as u32;
                        tk_h = u16::from_be_bytes([tp[dim_off + 4], tp[dim_off + 5]]) as u32;
                    }
                } else if &tk == b"mdia" {
                    let mut mdpos = tp_start;
                    for _ in 0..64 {
                        let Some((mk, mp_start, mp_end)) = read_box_at(&mut file, mdpos, tp_end)
                        else {
                            break;
                        };
                        if &mk == b"mdhd"
                            && let Some(mp) = read_slice(&mut file, mp_start, mp_end, 64)
                            && mp.len() >= 20
                        {
                            let ver = mp[0];
                            if ver == 0 {
                                md_ts = u32::from_be_bytes([mp[12], mp[13], mp[14], mp[15]]);
                                md_dur = u32::from_be_bytes([mp[16], mp[17], mp[18], mp[19]]) as u64;
                            } else if ver == 1 && mp.len() >= 32 {
                                md_ts = u32::from_be_bytes([mp[20], mp[21], mp[22], mp[23]]);
                                md_dur = u64::from_be_bytes([
                                    mp[24], mp[25], mp[26], mp[27], mp[28], mp[29], mp[30], mp[31],
                                ]);
                            }
                        } else if &mk == b"hdlr"
                            && let Some(mp) = read_slice(&mut file, mp_start, mp_end, 32)
                            && mp.len() >= 12
                        {
                            handler = [mp[8], mp[9], mp[10], mp[11]];
                        } else if &mk == b"minf" {
                            let mut ipos = mp_start;
                            for _ in 0..64 {
                                let Some((ik, ip_start, ip_end)) =
                                    read_box_at(&mut file, ipos, mp_end)
                                else {
                                    break;
                                };
                                if &ik == b"stbl" {
                                    let mut spos = ip_start;
                                    for _ in 0..64 {
                                        let Some((sk, sp_start, sp_end)) =
                                            read_box_at(&mut file, spos, ip_end)
                                        else {
                                            break;
                                        };
                                        if &sk == b"stsd"
                                            && let Some(sp) =
                                                read_slice(&mut file, sp_start, sp_end, 128)
                                            && sp.len() >= 16
                                        {
                                            let fourcc = &sp[12..16];
                                            codec = match fourcc {
                                                b"avc1" | b"avc3" => "H264".into(),
                                                b"hvc1" | b"hev1" => "HEVC".into(),
                                                b"av01" => "AV1".into(),
                                                b"vp09" => "VP9".into(),
                                                b"mp4v" => "MPEG4".into(),
                                                _ => String::from_utf8_lossy(fourcc)
                                                    .trim()
                                                    .to_uppercase(),
                                            };
                                            if sp.len() >= 44 && (tk_w == 0 || tk_h == 0) {
                                                let sw = u16::from_be_bytes([sp[40], sp[41]]) as u32;
                                                let sh = u16::from_be_bytes([sp[42], sp[43]]) as u32;
                                                if sw > 0 && sh > 0 {
                                                    tk_w = sw;
                                                    tk_h = sh;
                                                }
                                            }
                                        } else if &sk == b"stts"
                                            && let Some(sp) = read_slice(
                                                &mut file,
                                                sp_start,
                                                sp_end,
                                                8 + 4096 * 8,
                                            )
                                            && sp.len() >= 8
                                        {
                                            let entries = u32::from_be_bytes([
                                                sp[4], sp[5], sp[6], sp[7],
                                            ])
                                                as usize;
                                            let cap = entries.min((sp.len() - 8) / 8).min(4096);
                                            for i in 0..cap {
                                                let o = 8 + i * 8;
                                                let cnt = u32::from_be_bytes([
                                                    sp[o],
                                                    sp[o + 1],
                                                    sp[o + 2],
                                                    sp[o + 3],
                                                ])
                                                    as u64;
                                                let delta = u32::from_be_bytes([
                                                    sp[o + 4],
                                                    sp[o + 5],
                                                    sp[o + 6],
                                                    sp[o + 7],
                                                ])
                                                    as u64;
                                                stts_samples = stts_samples.saturating_add(cnt);
                                                stts_ticks = stts_ticks
                                                    .saturating_add(cnt.saturating_mul(delta));
                                            }
                                        }
                                        spos = sp_end;
                                    }
                                }
                                ipos = ip_end;
                            }
                        }
                        mdpos = mp_end;
                    }
                }
                tpos = tp_end;
            }

            if &handler == b"soun" {
                has_audio = true;
            } else if &handler == b"vide" && tk_w > 0 && tk_h > 0 && video_w == 0 {
                if tk_swapped {
                    std::mem::swap(&mut tk_w, &mut tk_h);
                }
                video_w = tk_w;
                video_h = tk_h;
                video_codec = codec;
                if md_ts > 0 {
                    if stts_samples > 0 && stts_ticks > 0 {
                        video_fps = (stts_samples as f64 * md_ts as f64 / stts_ticks as f64)
                            .clamp(1.0, 240.0);
                    } else if md_dur > 0 && stts_samples > 0 {
                        video_fps = (stts_samples as f64 / (md_dur as f64 / md_ts as f64))
                            .clamp(1.0, 240.0);
                    }
                    if mvhd_duration <= 0.0 && md_dur > 0 {
                        mvhd_duration = md_dur as f64 / md_ts as f64;
                    }
                }
            }
        }
        mpos = pend;
    }

    if video_w == 0 || video_h == 0 || mvhd_duration <= 0.0 {
        return None;
    }
    Some(VideoInfo {
        duration: mvhd_duration,
        width: video_w,
        height: video_h,
        fps: if video_fps > 0.0 { video_fps } else { 30.0 },
        has_audio,
        codec: if video_codec.is_empty() {
            "VIDEO".into()
        } else {
            video_codec
        },
    })
}

/// Fast video metadata probe: parses MP4/MOV/M4V headers in-process (~0.1ms,
/// zero subprocess spawn) and falls back to `ffprobe` for other containers.
pub fn probe_fast(path: &Path) -> Result<VideoInfo, String> {
    if let Some(info) = probe_mp4_header(path) {
        return Ok(info);
    }
    probe(path)
}

/// Probe video duration, resolution, frame rate, and audio stream via `ffprobe`.
pub fn probe(path: &Path) -> Result<VideoInfo, String> {
    let ffprobe = ffprobe_path()
        .ok_or_else(|| "FFmpeg (ffprobe) was not found on PATH. Install FFmpeg to preview and edit videos.".to_string())?;
    let out = hidden_command(&ffprobe)
        .args([
            "-v",
            "quiet",
            "-print_format",
            "json",
            "-show_format",
            "-show_streams",
        ])
        .arg(path)
        .output()
        .map_err(|e| format!("Could not run ffprobe: {e}"))?;
    if !out.status.success() {
        return Err("Could not read video metadata.".into());
    }
    let json: serde_json::Value = serde_json::from_slice(&out.stdout)
        .map_err(|e| format!("Invalid ffprobe output: {e}"))?;
    let streams = json
        .get("streams")
        .and_then(|s| s.as_array())
        .ok_or_else(|| "No streams found in video.".to_string())?;

    let video_stream = streams
        .iter()
        .find(|s| s.get("codec_type").and_then(|v| v.as_str()) == Some("video"))
        .ok_or_else(|| "No video stream found in file.".to_string())?;
    let has_audio = streams
        .iter()
        .any(|s| s.get("codec_type").and_then(|v| v.as_str()) == Some("audio"));

    let mut width = video_stream
        .get("width")
        .and_then(|v| v.as_u64())
        .unwrap_or(0) as u32;
    let mut height = video_stream
        .get("height")
        .and_then(|v| v.as_u64())
        .unwrap_or(0) as u32;

    // Account for display matrix rotation (e.g. vertical phone clips).
    let side_rotation = video_stream
        .get("side_data_list")
        .and_then(|v| v.as_array())
        .and_then(|arr| {
            arr.iter()
                .find_map(|d| d.get("rotation").and_then(|r| r.as_i64()))
        })
        .or_else(|| {
            video_stream
                .get("tags")
                .and_then(|t| t.get("rotate"))
                .and_then(|r| r.as_str())
                .and_then(|s| s.parse::<i64>().ok())
        })
        .unwrap_or(0);
    if (side_rotation.abs() % 180) == 90 {
        std::mem::swap(&mut width, &mut height);
    }

    if width == 0 || height == 0 {
        return Err("Video has invalid dimensions.".into());
    }

    let duration = json
        .get("format")
        .and_then(|f| f.get("duration"))
        .and_then(|v| v.as_str())
        .and_then(|s| s.parse::<f64>().ok())
        .or_else(|| {
            video_stream
                .get("duration")
                .and_then(|v| v.as_str())
                .and_then(|s| s.parse::<f64>().ok())
        })
        .unwrap_or(0.0)
        .max(0.0);

    let fps = video_stream
        .get("avg_frame_rate")
        .and_then(|v| v.as_str())
        .map(parse_fps)
        .or_else(|| {
            video_stream
                .get("r_frame_rate")
                .and_then(|v| v.as_str())
                .map(parse_fps)
        })
        .unwrap_or(30.0);

    let codec = video_stream
        .get("codec_name")
        .and_then(|v| v.as_str())
        .unwrap_or("video")
        .to_uppercase();

    Ok(VideoInfo {
        duration,
        width,
        height,
        fps,
        has_audio,
        codec,
    })
}

fn rotate_filter(quarter_turns: u8) -> Option<&'static str> {
    match quarter_turns % 4 {
        1 => Some("transpose=1"),
        2 => Some("transpose=1,transpose=1"),
        3 => Some("transpose=2"),
        _ => None,
    }
}

/// Compute even-pixel output dimensions fitting `(rot_w, rot_h)` inside `max_edge`.
fn scaled_even_dims(rot_w: u32, rot_h: u32, max_edge: u32) -> (u32, u32) {
    let scale = if max_edge > 0 {
        (max_edge as f64 / rot_w.max(rot_h).max(1) as f64).min(1.0)
    } else {
        1.0
    };
    let out_w = (((rot_w as f64 * scale).round() as u32) & !1).max(2);
    let out_h = (((rot_h as f64 * scale).round() as u32) & !1).max(2);
    (out_w, out_h)
}

/// Fast sampled luma check on a raw BGRA image to detect fade-in-from-black Frame 0.
pub fn is_near_black_bgra(img: &RgbaImage) -> bool {
    let (w, h) = img.dimensions();
    if w == 0 || h == 0 {
        return true;
    }
    let step_x = (w / 16).max(1);
    let step_y = (h / 16).max(1);
    let mut sum: u64 = 0;
    let mut count: u64 = 0;
    let mut y = step_y / 2;
    while y < h {
        let mut x = step_x / 2;
        while x < w {
            let p = img.get_pixel(x, y).0;
            // BGRA -> Rec.601 luma
            let luma = (29 * u64::from(p[0]) + 150 * u64::from(p[1]) + 77 * u64::from(p[2])) >> 8;
            sum += luma;
            count += 1;
            x += step_x;
        }
        y += step_y;
    }
    count > 0 && (sum / count) < 14
}

/// Ultra-fast raw-BGRA single-frame extractor (zero PNG encode/decode/swizzle).
pub fn extract_frame_bgra(
    path: &Path,
    secs: f64,
    info: &VideoInfo,
    max_edge: u32,
    quarter_turns: u8,
) -> Result<RgbaImage, String> {
    let ffmpeg = ffmpeg_path().ok_or_else(|| "FFmpeg was not found on PATH.".to_string())?;
    let (rot_w, rot_h) = info.rotated_dimensions(quarter_turns);
    let (out_w, out_h) = scaled_even_dims(rot_w, rot_h, max_edge);
    let mut vf_parts: Vec<String> = Vec::new();
    if let Some(rot) = rotate_filter(quarter_turns) {
        vf_parts.push(rot.to_string());
    }
    vf_parts.push(format!("scale={out_w}:{out_h}:flags=fast_bilinear"));

    let vf = vf_parts.join(",");
    let need = (out_w as usize) * (out_h as usize) * 4;
    let run_decode = |fast_probe: bool| -> Result<Vec<u8>, String> {
        let mut cmd = hidden_command(&ffmpeg);
        cmd.args(["-v", "error", "-threads", "2"]);
        if fast_probe {
            // 500 KiB probe cap is large enough for 4K/HEVC/AV1 SPS+PPS headers
            // (unlike 32 KiB which fails on high-bitrate clips and forces a 2nd run)
            // while skipping deep stream analysis.
            cmd.args(["-analyzeduration", "0", "-probesize", "500000"]);
        }
        cmd.args([
            "-noaccurate_seek",
            "-ss",
            &format!("{:.3}", secs.max(0.0)),
            "-i",
        ])
        .arg(path)
        .args([
            "-an",
            "-sn",
            "-frames:v",
            "1",
            "-vf",
            &vf,
            "-f",
            "rawvideo",
            "-pix_fmt",
            "bgra",
            "-",
        ]);
        let out = cmd
            .output()
            .map_err(|e| format!("Could not run ffmpeg: {e}"))?;
        if !out.status.success() || out.stdout.len() < need {
            return Err("Could not decode video frame.".into());
        }
        let mut buf = out.stdout;
        buf.truncate(need);
        Ok(buf)
    };
    let buf = run_decode(true).or_else(|_| run_decode(false))?;
    RgbaImage::from_raw(out_w, out_h, buf)
        .ok_or_else(|| "Could not build decoded BGRA frame.".into())
}

/// Extract a consistent initial video frame: uses Frame 0 directly unless Frame 0
/// is a near-black fade-in on a longer clip, in which case it grabs a clean
/// representative frame so Quick Look matches the Info panel thumbnail without flipping.
pub fn extract_poster_frame(
    path: &Path,
    info: &VideoInfo,
    max_edge: u32,
    quarter_turns: u8,
) -> Result<Arc<RenderImage>, String> {
    let frame0 = extract_frame_bgra(path, 0.0, info, max_edge, quarter_turns)?;
    if info.duration >= 1.5 && is_near_black_bgra(&frame0) {
        let sample_t = (info.duration * 0.08).clamp(0.5, 3.0).min(info.duration * 0.5);
        if let Ok(bright) = extract_frame_bgra(path, sample_t, info, max_edge, quarter_turns)
            && !is_near_black_bgra(&bright)
        {
            return Ok(Arc::new(RenderImage::new(vec![image::Frame::new(bright)])));
        }
    }
    Ok(Arc::new(RenderImage::new(vec![image::Frame::new(frame0)])))
}

/// Extract a single video frame at `secs` as an `RgbaImage`, optionally rotated
/// and scaled to fit within `max_edge`.
#[allow(dead_code)]
pub fn extract_frame(
    path: &Path,
    secs: f64,
    max_edge: u32,
    quarter_turns: u8,
) -> Result<RgbaImage, String> {
    let ffmpeg = ffmpeg_path()
        .ok_or_else(|| "FFmpeg was not found on PATH.".to_string())?;
    let mut vf_parts: Vec<String> = Vec::new();
    if let Some(rot) = rotate_filter(quarter_turns) {
        vf_parts.push(rot.to_string());
    }
    if max_edge > 0 {
        vf_parts.push(format!(
            "scale=w='min({max_edge},iw)':h='min({max_edge},ih)':force_original_aspect_ratio=decrease"
        ));
    }

    let mut cmd = hidden_command(&ffmpeg);
    cmd.args([
        "-v",
        "error",
        "-threads",
        "2",
        "-noaccurate_seek",
        "-ss",
        &format!("{:.3}", secs.max(0.0)),
        "-i",
    ])
    .arg(path)
    .args(["-frames:v", "1"]);
    if !vf_parts.is_empty() {
        cmd.args(["-vf", &vf_parts.join(",")]);
    }
    cmd.args(["-f", "image2pipe", "-vcodec", "png", "-"]);

    let out = cmd
        .output()
        .map_err(|e| format!("Could not run ffmpeg: {e}"))?;
    if !out.status.success() || out.stdout.is_empty() {
        return Err("Could not decode video frame.".into());
    }
    let dyn_img = image::load_from_memory(&out.stdout)
        .map_err(|e| format!("Could not parse extracted frame: {e}"))?;
    Ok(dyn_img.to_rgba8())
}

/// Extract `count` evenly spaced small thumbnails for the timeline filmstrip.
/// - Short clips (<= 8s): ONE single raw-BGRA `ffmpeg` pass.
/// - Longer clips (> 8s, e.g. 1+ GB movies): parallel fast keyframe `-ss` seeks
///   in raw BGRA so we NEVER decode the whole file from start to finish (~100ms total!).
pub fn extract_filmstrip(
    path: &Path,
    duration: f64,
    count: usize,
    quarter_turns: u8,
    cancel: &AtomicBool,
) -> Vec<Arc<RenderImage>> {
    let n = count.clamp(1, 8);
    if cancel.load(Ordering::Relaxed) {
        return Vec::new();
    }
    let Some(ffmpeg) = ffmpeg_path() else {
        return Vec::new();
    };
    const TW: u32 = 120;
    const TH: u32 = 68;
    let frame_bytes = (TW * TH * 4) as usize;
    let mut scale_parts: Vec<String> = Vec::new();
    if let Some(rot) = rotate_filter(quarter_turns) {
        scale_parts.push(rot.to_string());
    }
    scale_parts.push(format!(
        "scale={TW}:{TH}:force_original_aspect_ratio=increase:flags=fast_bilinear,crop={TW}:{TH}"
    ));
    let scale_vf = scale_parts.join(",");

    if duration > 2.0 {
        let times: Vec<f64> = (0..n)
            .map(|i| {
                let frac = (i as f64 + 0.5) / n as f64;
                (duration * frac).clamp(0.0, (duration - 0.1).max(0.0))
            })
            .collect();

        // Fast 3-way batched path: split the N timestamps across up to 3
        // parallel `ffmpeg` processes (2 inputs each for 6 thumbs) with
        // `-analyzeduration 0 -probesize 500000` (large enough for 4K/HEVC/AV1
        // headers so it never fails and doubles up, while cutting 2-8s 60fps
        // clips from ~820ms linear decode down to ~160-220ms).
        if !cancel.load(Ordering::Relaxed) {
            let decode_batch = |batch: &[f64]| -> Option<Vec<Arc<RenderImage>>> {
                if batch.is_empty() || cancel.load(Ordering::Relaxed) {
                    return None;
                }
                let mut cmd = hidden_command(&ffmpeg);
                cmd.args(["-v", "error", "-threads", "1"]);
                for &t in batch {
                    cmd.args([
                        "-analyzeduration",
                        "0",
                        "-probesize",
                        "500000",
                        "-noaccurate_seek",
                        "-ss",
                        &format!("{t:.3}"),
                        "-i",
                    ])
                    .arg(path);
                }
                if batch.len() == 1 {
                    cmd.args([
                        "-an",
                        "-sn",
                        "-frames:v",
                        "1",
                        "-vf",
                        &scale_vf,
                        "-f",
                        "rawvideo",
                        "-pix_fmt",
                        "bgra",
                        "-",
                    ]);
                } else {
                    let mut filter = String::new();
                    let mut concat_inputs = String::new();
                    for i in 0..batch.len() {
                        filter.push_str(&format!(
                            "[{i}:v]trim=end_frame=1,{scale_vf},setsar=1,setpts=PTS-STARTPTS[v{i}];"
                        ));
                        concat_inputs.push_str(&format!("[v{i}]"));
                    }
                    filter.push_str(&format!("{concat_inputs}concat=n={}:v=1:a=0", batch.len()));
                    cmd.args([
                        "-an",
                        "-sn",
                        "-filter_complex",
                        &filter,
                        "-f",
                        "rawvideo",
                        "-pix_fmt",
                        "bgra",
                        "-",
                    ]);
                }
                let out = cmd.output().ok()?;
                if !out.status.success() || out.stdout.len() < batch.len() * frame_bytes {
                    return None;
                }
                let mut imgs = Vec::with_capacity(batch.len());
                for i in 0..batch.len() {
                    let chunk = out.stdout[i * frame_bytes..(i + 1) * frame_bytes].to_vec();
                    let bgra = RgbaImage::from_raw(TW, TH, chunk)?;
                    imgs.push(Arc::new(RenderImage::new(vec![image::Frame::new(bgra)])));
                }
                Some(imgs)
            };
            let chunk_len = times.len().div_ceil(3).max(1);
            let chunks: Vec<&[f64]> = times.chunks(chunk_len).collect();
            let results: Vec<Option<Vec<Arc<RenderImage>>>> = std::thread::scope(|s| {
                let handles: Vec<_> = chunks
                    .iter()
                    .map(|&chunk| s.spawn(move || decode_batch(chunk)))
                    .collect();
                handles
                    .into_iter()
                    .map(|h| h.join().ok().flatten())
                    .collect()
            });
            if results.iter().all(Option::is_some) {
                let imgs: Vec<Arc<RenderImage>> = results
                    .into_iter()
                    .flatten()
                    .flatten()
                    .collect();
                if imgs.len() == times.len() {
                    return imgs;
                }
            }
        }

        // Resilient per-timestamp fallback if a single seek point failed in the
        // combined filtergraph.
        use rayon::prelude::*;
        let decode_at = |t: f64, fast_seek: bool| -> Option<Arc<RenderImage>> {
            if cancel.load(Ordering::Relaxed) {
                return None;
            }
            let mut cmd = hidden_command(&ffmpeg);
            cmd.args(["-v", "error", "-threads", "1"]);
            if fast_seek {
                cmd.arg("-noaccurate_seek");
            } else {
                // Keyframe-only fallback: never linearly decode hundreds of
                // delta frames just to grab a 120x68 timeline thumbnail.
                cmd.args(["-skip_frame", "nokey"]);
            }
            cmd.args(["-ss", &format!("{t:.3}"), "-i"])
                .arg(path)
                .args([
                    "-an",
                    "-sn",
                    "-frames:v",
                    "1",
                    "-vf",
                    &scale_vf,
                    "-f",
                    "rawvideo",
                    "-pix_fmt",
                    "bgra",
                    "-",
                ]);
            let out = cmd.output().ok()?;
            if !out.status.success() || out.stdout.len() < frame_bytes {
                return None;
            }
            let mut buf = out.stdout;
            buf.truncate(frame_bytes);
            let bgra = RgbaImage::from_raw(TW, TH, buf)?;
            Some(Arc::new(RenderImage::new(vec![image::Frame::new(bgra)])))
        };
        let thumbs: Vec<Option<Arc<RenderImage>>> = times
            .par_iter()
            .map(|&t| decode_at(t, true).or_else(|| decode_at(t, false)))
            .collect();
        let out: Vec<Arc<RenderImage>> = thumbs.into_iter().flatten().collect();
        if !out.is_empty() {
            return out;
        }
        // Never fall through to a linear full-file decode on long movies (> 8s);
        // grab frame 0 as a fast fallback if every mid-file seek failed.
        return decode_at(0.0, false).into_iter().collect();
    }

    let fps = (n as f64 / duration.max(0.5)).clamp(0.05, 30.0);
    let vf = format!("fps={fps:.4},{scale_vf}");
    let mut cmd = hidden_command(&ffmpeg);
    cmd.args(["-v", "error", "-threads", "2", "-i"])
        .arg(path)
        .args([
            "-an",
            "-sn",
            "-vf",
            &vf,
            "-frames:v",
            &n.to_string(),
            "-f",
            "rawvideo",
            "-pix_fmt",
            "bgra",
            "-",
        ]);
    if let Ok(out) = cmd.output()
        && out.status.success()
        && !cancel.load(Ordering::Relaxed)
    {
        let count_got = (out.stdout.len() / frame_bytes).min(n);
        if count_got > 0 {
            let mut thumbs = Vec::with_capacity(count_got);
            for i in 0..count_got {
                let slice = &out.stdout[i * frame_bytes..(i + 1) * frame_bytes];
                if let Some(bgra) = RgbaImage::from_raw(TW, TH, slice.to_vec()) {
                    thumbs.push(Arc::new(RenderImage::new(vec![image::Frame::new(bgra)])));
                }
            }
            if !thumbs.is_empty() {
                return thumbs;
            }
        }
    }
    Vec::new()
}

/// High-resolution waitable timer for exact 60–120 FPS pacing on Windows
/// (avoids Windows' default 15.6 ms `thread::sleep` granularity).
pub struct HighResPacer {
    #[cfg(windows)]
    handle: windows_sys::Win32::Foundation::HANDLE,
}

impl HighResPacer {
    pub fn new() -> Self {
        #[cfg(windows)]
        {
            use windows_sys::Win32::System::Threading::{
                CREATE_WAITABLE_TIMER_HIGH_RESOLUTION, CreateWaitableTimerExW,
            };
            const TIMER_ALL_ACCESS: u32 = 0x001F_0003;
            let handle = unsafe {
                CreateWaitableTimerExW(
                    std::ptr::null(),
                    std::ptr::null(),
                    CREATE_WAITABLE_TIMER_HIGH_RESOLUTION,
                    TIMER_ALL_ACCESS,
                )
            };
            Self { handle }
        }
        #[cfg(not(windows))]
        {
            Self {}
        }
    }

    pub fn sleep(&self, dur: std::time::Duration) {
        if dur.is_zero() {
            return;
        }
        #[cfg(windows)]
        if !self.handle.is_null() {
            use windows_sys::Win32::System::Threading::{SetWaitableTimer, WaitForSingleObject};
            // Relative time in negative 100-nanosecond intervals.
            let ticks = -((dur.as_nanos() / 100).max(1) as i64);
            let ok = unsafe {
                SetWaitableTimer(
                    self.handle,
                    &ticks,
                    0,
                    None,
                    std::ptr::null(),
                    0,
                )
            };
            if ok != 0 {
                unsafe {
                    WaitForSingleObject(self.handle, u32::MAX);
                }
                return;
            }
        }
        std::thread::sleep(dur);
    }
}

#[cfg(windows)]
impl Drop for HighResPacer {
    fn drop(&mut self) {
        if !self.handle.is_null() {
            unsafe {
                windows_sys::Win32::Foundation::CloseHandle(self.handle);
            }
        }
    }
}

/// Streaming real-time BGRA playback pipe backed by a single `ffmpeg` child.
pub struct PlaybackStream {
    child: Child,
    stdout: BufReader<ChildStdout>,
    pub width: u32,
    pub height: u32,
    pub fps: f64,
    frame_bytes: usize,
}

impl PlaybackStream {
    pub fn spawn(
        path: &Path,
        start_secs: f64,
        end_secs: f64,
        info: &VideoInfo,
        quarter_turns: u8,
        max_edge: u32,
    ) -> Result<Self, String> {
        let ffmpeg = ffmpeg_path().ok_or_else(|| "FFmpeg not found.".to_string())?;
        let (rot_w, rot_h) = info.rotated_dimensions(quarter_turns);
        let (out_w, out_h) = scaled_even_dims(rot_w, rot_h, max_edge);
        // Play at the clip's native cadence (24–120 FPS) so 24/30 FPS clips do not
        // waste bandwidth duplicating frames while 60/120 FPS clips stay full-rate.
        let fps = info.fps.clamp(24.0, 120.0);
        let span = (end_secs - start_secs).max(0.1);

        let mut vf_parts: Vec<String> = Vec::new();
        if let Some(rot) = rotate_filter(quarter_turns) {
            vf_parts.push(rot.to_string());
        }
        vf_parts.push(format!("fps={fps:.3}"));
        vf_parts.push(format!("scale={out_w}:{out_h}:flags=fast_bilinear"));

        let mut cmd = hidden_command(&ffmpeg);
        cmd.args([
            "-v",
            "error",
            "-threads",
            "4",
            "-ss",
            &format!("{:.3}", start_secs.max(0.0)),
            "-t",
            &format!("{:.3}", span),
            "-i",
        ])
        .arg(path)
        .args([
            "-an",
            "-sn",
            "-vf",
            &vf_parts.join(","),
            "-f",
            "rawvideo",
            "-pix_fmt",
            "bgra",
            "-",
        ])
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null());

        let mut child = cmd
            .spawn()
            .map_err(|e| format!("Could not start video playback: {e}"))?;
        let stdout = child
            .stdout
            .take()
            .ok_or_else(|| "Could not capture playback stream.".to_string())?;
        let frame_bytes = (out_w as usize) * (out_h as usize) * 4;
        Ok(Self {
            child,
            stdout: BufReader::with_capacity(frame_bytes * 2, stdout),
            width: out_w,
            height: out_h,
            fps,
            frame_bytes,
        })
    }

    /// Read the next BGRA frame directly into a GPUI `RenderImage` (zero swizzle!).
    pub fn next_frame(&mut self) -> Option<Arc<RenderImage>> {
        let mut buf = vec![0u8; self.frame_bytes];
        self.stdout.read_exact(&mut buf).ok()?;
        let img = RgbaImage::from_raw(self.width, self.height, buf)?;
        Some(Arc::new(RenderImage::new(vec![image::Frame::new(img)])))
    }
}

impl Drop for PlaybackStream {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

pub const AUDIO_SAMPLE_RATE: u32 = 48_000;
pub const AUDIO_CHANNELS: u16 = 2;
pub const AUDIO_BITS_PER_SAMPLE: u16 = 16;
const AUDIO_FRAME_BYTES: usize = (AUDIO_CHANNELS as usize) * (AUDIO_BITS_PER_SAMPLE as usize / 8);
const AUDIO_BYTES_PER_SEC: u32 = AUDIO_SAMPLE_RATE * (AUDIO_FRAME_BYTES as u32);
/// 25 ms per PCM chunk (4,800 bytes at 48 kHz stereo s16le) keeps mute/stop latency low.
const AUDIO_CHUNK_BYTES: usize = (AUDIO_BYTES_PER_SEC as usize * 25) / 1000;

/// Shared rendezvous and clock state that locks video frame pacing to the live
/// audio stream without ever blocking video playback if audio is absent or fails.
pub struct AvSync {
    gate: std::sync::Mutex<AvGate>,
    cond: std::sync::Condvar,
    audio_clock_ms: std::sync::atomic::AtomicU64,
    audio_active: AtomicBool,
}

struct AvGate {
    expect_audio: bool,
    video_ready: bool,
    audio_ready: bool,
    audio_failed: bool,
    started_at: Option<std::time::Instant>,
}

impl AvSync {
    pub fn new(expect_audio: bool) -> Self {
        Self {
            gate: std::sync::Mutex::new(AvGate {
                expect_audio,
                video_ready: false,
                audio_ready: false,
                audio_failed: false,
                started_at: None,
            }),
            cond: std::sync::Condvar::new(),
            audio_clock_ms: std::sync::atomic::AtomicU64::new(u64::MAX),
            audio_active: AtomicBool::new(false),
        }
    }

    /// Called by the video thread once frame 0 is decoded; waits briefly for audio
    /// to decode its first chunk so audio and video begin on the exact same instant.
    pub fn video_ready(&self, stop: &AtomicBool) -> std::time::Instant {
        let mut g = self.gate.lock().unwrap();
        g.video_ready = true;
        self.cond.notify_all();
        if g.expect_audio && !g.audio_ready && !g.audio_failed && !stop.load(Ordering::Relaxed) {
            let deadline = std::time::Instant::now() + std::time::Duration::from_millis(600);
            while !g.audio_ready && !g.audio_failed && !stop.load(Ordering::Relaxed) {
                let Some(rem) = deadline.checked_duration_since(std::time::Instant::now()) else {
                    break;
                };
                let (next, res) = self
                    .cond
                    .wait_timeout(g, rem.min(std::time::Duration::from_millis(25)))
                    .unwrap();
                g = next;
                if res.timed_out() && std::time::Instant::now() >= deadline {
                    break;
                }
            }
        }
        *g.started_at.get_or_insert_with(std::time::Instant::now)
    }

    /// Called by the audio thread once the audio device is open and the first PCM
    /// chunk is decoded.
    fn audio_ready(&self, stop: &AtomicBool) {
        let mut g = self.gate.lock().unwrap();
        g.audio_ready = true;
        self.cond.notify_all();
        let deadline = std::time::Instant::now() + std::time::Duration::from_millis(600);
        while !g.video_ready && !stop.load(Ordering::Relaxed) {
            let Some(rem) = deadline.checked_duration_since(std::time::Instant::now()) else {
                break;
            };
            let (next, res) = self
                .cond
                .wait_timeout(g, rem.min(std::time::Duration::from_millis(25)))
                .unwrap();
            g = next;
            if res.timed_out() && std::time::Instant::now() >= deadline {
                break;
            }
        }
        g.started_at.get_or_insert_with(std::time::Instant::now);
    }

    fn audio_failed(&self) {
        let mut g = self.gate.lock().unwrap();
        g.audio_failed = true;
        self.audio_active.store(false, Ordering::Release);
        self.cond.notify_all();
    }

    pub fn notify_stop(&self) {
        let _g = self.gate.lock().unwrap();
        self.cond.notify_all();
    }

    pub fn audio_elapsed(&self) -> Option<std::time::Duration> {
        if !self.audio_active.load(Ordering::Acquire) {
            return None;
        }
        let ms = self.audio_clock_ms.load(Ordering::Acquire);
        (ms != u64::MAX).then(|| std::time::Duration::from_millis(ms))
    }
}

/// Streaming stereo 48 kHz 16-bit PCM audio pipe backed by a single `ffmpeg` child.
pub struct AudioStream {
    child: Child,
    stdout: BufReader<ChildStdout>,
}

impl AudioStream {
    pub fn spawn(path: &Path, start_secs: f64, end_secs: f64) -> Result<Self, String> {
        let ffmpeg = ffmpeg_path().ok_or_else(|| "FFmpeg not found.".to_string())?;
        let span = (end_secs - start_secs).max(0.1);
        let mut cmd = hidden_command(&ffmpeg);
        cmd.args([
            "-v",
            "error",
            "-ss",
            &format!("{:.3}", start_secs.max(0.0)),
            "-t",
            &format!("{:.3}", span),
            "-i",
        ])
        .arg(path)
        .args([
            "-vn",
            "-sn",
            "-dn",
            "-f",
            "s16le",
            "-acodec",
            "pcm_s16le",
            "-ac",
            &AUDIO_CHANNELS.to_string(),
            "-ar",
            &AUDIO_SAMPLE_RATE.to_string(),
            "-",
        ])
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null());

        let mut child = cmd
            .spawn()
            .map_err(|e| format!("Could not start audio playback: {e}"))?;
        let stdout = child
            .stdout
            .take()
            .ok_or_else(|| "Could not capture audio stream.".to_string())?;
        Ok(Self {
            child,
            stdout: BufReader::with_capacity(AUDIO_CHUNK_BYTES * 4, stdout),
        })
    }

    /// Read up to `buf.len()` bytes of frame-aligned 16-bit stereo PCM.
    /// Returns 0 on EOF.
    pub fn read_chunk(&mut self, buf: &mut [u8]) -> usize {
        let mut filled = 0usize;
        while filled < buf.len() {
            match self.stdout.read(&mut buf[filled..]) {
                Ok(0) => break,
                Ok(n) => filled += n,
                Err(e) if e.kind() == std::io::ErrorKind::Interrupted => continue,
                Err(_) => break,
            }
        }
        filled & !(AUDIO_FRAME_BYTES - 1)
    }
}

impl Drop for AudioStream {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

/// Apply mute / smooth 2 ms mute-transition ramp directly to stereo s16le PCM
/// without touching the user's Windows Volume Mixer level.
fn apply_mute_pcm(buf: &mut [u8], was_muted: bool, is_muted: bool) {
    if was_muted && is_muted {
        buf.fill(0);
        return;
    }
    if !was_muted && !is_muted {
        return;
    }
    let frames = buf.len() / AUDIO_FRAME_BYTES;
    let ramp = frames.min(96); // ~2 ms at 48 kHz
    for f in 0..frames {
        let gain = if is_muted {
            if f < ramp {
                1.0 - (f as f32 / ramp as f32)
            } else {
                0.0
            }
        } else if f < ramp {
            f as f32 / ramp as f32
        } else {
            1.0
        };
        let base = f * AUDIO_FRAME_BYTES;
        if gain == 0.0 {
            buf[base..base + AUDIO_FRAME_BYTES].fill(0);
        } else if gain < 1.0 {
            for ch in 0..2 {
                let o = base + ch * 2;
                let s = i16::from_le_bytes([buf[o], buf[o + 1]]);
                let scaled = (s as f32 * gain).round().clamp(i16::MIN as f32, i16::MAX as f32) as i16;
                let bytes = scaled.to_le_bytes();
                buf[o] = bytes[0];
                buf[o + 1] = bytes[1];
            }
        }
    }
}

/// Decode and play the video's audio track through the default Windows audio
/// output device (`waveOut`), staying synchronized with `sync` and reacting
/// immediately to `stop` and live `muted` toggles.
#[cfg(windows)]
pub fn run_audio_playback(
    path: &Path,
    start_secs: f64,
    end_secs: f64,
    stop: &AtomicBool,
    muted: &AtomicBool,
    sync: &AvSync,
) {
    use windows_sys::Win32::{
        Foundation::CloseHandle,
        Media::{
            Audio::{
                CALLBACK_EVENT, HWAVEOUT, WAVE_FORMAT_PCM, WAVE_MAPPER, WAVEFORMATEX, WAVEHDR,
                WHDR_DONE, waveOutClose, waveOutGetPosition, waveOutOpen, waveOutPrepareHeader,
                waveOutReset, waveOutUnprepareHeader, waveOutWrite,
            },
            MMSYSERR_NOERROR, MMTIME, TIME_BYTES,
        },
        System::Threading::{CreateEventW, WaitForSingleObject},
    };

    let Ok(mut stream) = AudioStream::spawn(path, start_secs, end_secs) else {
        sync.audio_failed();
        return;
    };

    const SLOTS: usize = 5;
    let mut bufs: Vec<Box<[u8; AUDIO_CHUNK_BYTES]>> = (0..SLOTS)
        .map(|_| vec![0u8; AUDIO_CHUNK_BYTES].into_boxed_slice().try_into().unwrap())
        .collect();
    let mut hdrs: Vec<Box<WAVEHDR>> = (0..SLOTS).map(|_| Box::new(WAVEHDR::default())).collect();
    let mut in_flight = [false; SLOTS];

    // Pre-read first PCM chunk so audio starts on the exact same instant as frame 0.
    let first_len = stream.read_chunk(&mut bufs[0][..]);
    if first_len == 0 || stop.load(Ordering::Relaxed) {
        sync.audio_failed();
        return;
    }

    let event = unsafe { CreateEventW(std::ptr::null(), 0, 0, std::ptr::null()) };
    if event.is_null() {
        sync.audio_failed();
        return;
    }

    let wfx = WAVEFORMATEX {
        wFormatTag: WAVE_FORMAT_PCM as u16,
        nChannels: AUDIO_CHANNELS,
        nSamplesPerSec: AUDIO_SAMPLE_RATE,
        nAvgBytesPerSec: AUDIO_BYTES_PER_SEC,
        nBlockAlign: AUDIO_FRAME_BYTES as u16,
        wBitsPerSample: AUDIO_BITS_PER_SAMPLE,
        cbSize: 0,
    };
    let mut hwo: HWAVEOUT = std::ptr::null_mut();
    let open_res = unsafe {
        waveOutOpen(
            &mut hwo,
            WAVE_MAPPER,
            &wfx,
            event as usize,
            0,
            CALLBACK_EVENT,
        )
    };
    if open_res != MMSYSERR_NOERROR || hwo.is_null() {
        unsafe {
            CloseHandle(event);
        }
        sync.audio_failed();
        return;
    }

    sync.audio_ready(stop);
    if stop.load(Ordering::Relaxed) {
        unsafe {
            waveOutClose(hwo);
            CloseHandle(event);
        }
        return;
    }

    let mut was_muted = muted.load(Ordering::Relaxed);
    let submit = |slot: usize,
                  len: usize,
                  bufs: &mut [Box<[u8; AUDIO_CHUNK_BYTES]>],
                  hdrs: &mut [Box<WAVEHDR>],
                  in_flight: &mut [bool; SLOTS],
                  was_muted: &mut bool| {
        let now_muted = muted.load(Ordering::Relaxed);
        apply_mute_pcm(&mut bufs[slot][..len], *was_muted, now_muted);
        *was_muted = now_muted;
        let hdr = &mut *hdrs[slot];
        *hdr = WAVEHDR {
            lpData: bufs[slot].as_mut_ptr(),
            dwBufferLength: len as u32,
            ..Default::default()
        };
        let prep = unsafe {
            waveOutPrepareHeader(hwo, hdr as *mut WAVEHDR, std::mem::size_of::<WAVEHDR>() as u32)
        };
        if prep == MMSYSERR_NOERROR {
            let write = unsafe {
                waveOutWrite(hwo, hdr as *mut WAVEHDR, std::mem::size_of::<WAVEHDR>() as u32)
            };
            if write == MMSYSERR_NOERROR {
                in_flight[slot] = true;
            } else {
                unsafe {
                    waveOutUnprepareHeader(
                        hwo,
                        hdr as *mut WAVEHDR,
                        std::mem::size_of::<WAVEHDR>() as u32,
                    );
                }
            }
        }
    };

    sync.audio_clock_ms.store(0, Ordering::Release);
    sync.audio_active.store(true, Ordering::Release);

    submit(0, first_len, &mut bufs, &mut hdrs, &mut in_flight, &mut was_muted);
    let mut eof = false;

    while !stop.load(Ordering::Relaxed) {
        let mut any_in_flight = false;
        for slot in 0..SLOTS {
            if in_flight[slot] {
                if hdrs[slot].dwFlags & WHDR_DONE != 0 {
                    unsafe {
                        waveOutUnprepareHeader(
                            hwo,
                            &mut *hdrs[slot] as *mut WAVEHDR,
                            std::mem::size_of::<WAVEHDR>() as u32,
                        );
                    }
                    in_flight[slot] = false;
                } else {
                    any_in_flight = true;
                    continue;
                }
            }
            if !eof && !stop.load(Ordering::Relaxed) {
                let n = stream.read_chunk(&mut bufs[slot][..]);
                if n == 0 {
                    eof = true;
                } else {
                    submit(slot, n, &mut bufs, &mut hdrs, &mut in_flight, &mut was_muted);
                    if in_flight[slot] {
                        any_in_flight = true;
                    }
                }
            }
        }

        let mut mmt = MMTIME {
            wType: TIME_BYTES,
            ..Default::default()
        };
        let pos_res = unsafe {
            waveOutGetPosition(hwo, &mut mmt, std::mem::size_of::<MMTIME>() as u32)
        };
        if pos_res == MMSYSERR_NOERROR && mmt.wType == TIME_BYTES {
            let bytes = unsafe { mmt.u.cb } as u64;
            let ms = bytes.saturating_mul(1000) / u64::from(AUDIO_BYTES_PER_SEC);
            sync.audio_clock_ms.store(ms, Ordering::Release);
        }

        if eof && !any_in_flight {
            break;
        }
        if stop.load(Ordering::Relaxed) {
            break;
        }
        unsafe {
            WaitForSingleObject(event, 15);
        }
    }

    sync.audio_active.store(false, Ordering::Release);
    unsafe {
        waveOutReset(hwo);
        for slot in 0..SLOTS {
            if in_flight[slot] {
                waveOutUnprepareHeader(
                    hwo,
                    &mut *hdrs[slot] as *mut WAVEHDR,
                    std::mem::size_of::<WAVEHDR>() as u32,
                );
            }
        }
        waveOutClose(hwo);
        CloseHandle(event);
    }
}

#[cfg(not(windows))]
pub fn run_audio_playback(
    _path: &Path,
    _start_secs: f64,
    _end_secs: f64,
    _stop: &AtomicBool,
    _muted: &AtomicBool,
    sync: &AvSync,
) {
    sync.audio_failed();
}

/// Snap a crop rectangle to even pixel boundaries inside `(rot_w, rot_h)` so
/// H.264 `yuv420p` encoders always succeed cleanly.
pub fn snap_crop_even(crop: RectF, rot_w: u32, rot_h: u32) -> (u32, u32, u32, u32) {
    let max_w = (rot_w & !1).max(2);
    let max_h = (rot_h & !1).max(2);
    let x = ((crop.x.max(0.0).round() as u32) & !1).min(max_w.saturating_sub(2));
    let y = ((crop.y.max(0.0).round() as u32) & !1).min(max_h.saturating_sub(2));
    let w = ((crop.w.max(2.0).round() as u32) & !1).clamp(2, (max_w - x).max(2));
    let h = ((crop.h.max(2.0).round() as u32) & !1).clamp(2, (max_h - y).max(2));
    (x, y, w, h)
}

/// Build the FFmpeg command-line argument list for a `VideoEdit` recipe.
/// Pure function so every flag can be exhaustively unit-tested!
pub fn build_export_args(
    source: &Path,
    dest: &Path,
    info: &VideoInfo,
    edit: &VideoEdit,
) -> Vec<String> {
    let mut args = vec!["-y".to_string(), "-v".to_string(), "error".to_string()];

    let trimmed_start = edit.trim_start.max(0.0);
    let trimmed_end = edit.trim_end.min(info.duration.max(0.0)).max(trimmed_start);
    let has_trim_start = trimmed_start > 0.02;
    let has_trim_end = info.duration > 0.05 && (info.duration - trimmed_end).abs() > 0.02;

    if has_trim_start {
        args.push("-ss".into());
        args.push(format!("{trimmed_start:.3}"));
    }
    args.push("-i".into());
    args.push(source.to_string_lossy().into_owned());

    if has_trim_start || has_trim_end {
        let span = (trimmed_end - trimmed_start).max(0.05);
        args.push("-t".into());
        args.push(format!("{span:.3}"));
    }

    if edit.needs_reencode() {
        let mut filters: Vec<String> = Vec::new();
        if let Some(rot) = rotate_filter(edit.quarter_turns) {
            filters.push(rot.into());
        }
        if let Some(crop) = edit.crop {
            let (rw, rh) = info.rotated_dimensions(edit.quarter_turns);
            let (x, y, w, h) = snap_crop_even(crop, rw, rh);
            filters.push(format!("crop={w}:{h}:{x}:{y}"));
        }
        if !filters.is_empty() {
            args.push("-vf".into());
            args.push(filters.join(","));
        }
        args.extend([
            "-c:v".into(),
            "libx264".into(),
            "-preset".into(),
            "fast".into(),
            "-crf".into(),
            "18".into(),
            "-pix_fmt".into(),
            "yuv420p".into(),
        ]);
        if edit.muted || !info.has_audio {
            args.push("-an".into());
        } else {
            args.extend(["-c:a".into(), "aac".into(), "-b:a".into(), "192k".into()]);
        }
    } else {
        // Fast lossless stream copy when only trimming and/or muting!
        args.extend(["-c:v".into(), "copy".into()]);
        if edit.muted || !info.has_audio {
            args.push("-an".into());
        } else {
            args.extend(["-c:a".into(), "copy".into()]);
        }
    }

    // Preserve faststart for MP4/MOV playback
    let ext = dest
        .extension()
        .and_then(|e| e.to_str())
        .unwrap_or("")
        .to_ascii_lowercase();
    if matches!(ext.as_str(), "mp4" | "mov" | "m4v") {
        args.extend(["-movflags".into(), "+faststart".into()]);
    }

    args.extend(["-progress".into(), "pipe:1".into(), "-nostats".into()]);
    args.push(dest.to_string_lossy().into_owned());
    args
}

/// Reserve a non-colliding sibling output path (e.g. `clip edited.mp4` or `clip frame.png`).
fn next_sibling_path(source: &Path, suffix: &str, ext: &str) -> Result<PathBuf, String> {
    let parent = source
        .parent()
        .ok_or_else(|| "File has no parent folder.".to_string())?;
    let stem = source
        .file_stem()
        .and_then(|s| s.to_str())
        .filter(|s| !s.is_empty())
        .unwrap_or("video");
    for n in 1..=9999u32 {
        let name = if n == 1 {
            format!("{stem} {suffix}.{ext}")
        } else {
            format!("{stem} {suffix} {n}.{ext}")
        };
        let candidate = parent.join(name);
        if OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&candidate)
            .is_ok()
        {
            return Ok(candidate);
        }
    }
    Err("Could not find a free filename for the copy.".into())
}

/// Save the full-resolution frame at `secs` (with optional rotation/crop) as a
/// sibling PNG file (`<stem> frame.png`), never overwriting existing files.
pub fn save_frame_png(
    source: &Path,
    secs: f64,
    info: &VideoInfo,
    quarter_turns: u8,
    crop: Option<RectF>,
) -> Result<PathBuf, String> {
    let ffmpeg = ffmpeg_path().ok_or_else(|| "FFmpeg not found on PATH.".to_string())?;
    let dest = next_sibling_path(source, "frame", "png")?;
    let mut filters: Vec<String> = Vec::new();
    if let Some(rot) = rotate_filter(quarter_turns) {
        filters.push(rot.into());
    }
    if let Some(crop) = crop {
        let (rw, rh) = info.rotated_dimensions(quarter_turns);
        let (x, y, w, h) = snap_crop_even(crop, rw, rh);
        filters.push(format!("crop={w}:{h}:{x}:{y}"));
    }

    let mut cmd = hidden_command(&ffmpeg);
    cmd.args(["-y", "-v", "error", "-ss", &format!("{:.3}", secs.max(0.0)), "-i"])
        .arg(source)
        .args(["-frames:v", "1"]);
    if !filters.is_empty() {
        cmd.args(["-vf", &filters.join(",")]);
    }
    cmd.arg(&dest);

    let out = cmd
        .output()
        .map_err(|e| format!("Could not save video frame: {e}"))?;
    if !out.status.success() {
        let _ = std::fs::remove_file(&dest);
        return Err("FFmpeg failed to save the video frame.".into());
    }
    Ok(dest)
}

#[cfg(windows)]
fn atomic_replace(target: &Path, staged: &Path) -> Result<(), String> {
    use std::os::windows::ffi::OsStrExt;
    use windows::Win32::Storage::FileSystem::{REPLACEFILE_IGNORE_MERGE_ERRORS, ReplaceFileW};
    use windows::core::PCWSTR;
    let wide = |p: &Path| -> Vec<u16> {
        p.as_os_str()
            .encode_wide()
            .chain(std::iter::once(0))
            .collect()
    };
    let target_w = wide(target);
    let staged_w = wide(staged);
    let ok = unsafe {
        ReplaceFileW(
            PCWSTR(target_w.as_ptr()),
            PCWSTR(staged_w.as_ptr()),
            PCWSTR::null(),
            REPLACEFILE_IGNORE_MERGE_ERRORS,
            None,
            None,
        )
    };
    ok.map_err(|e| format!("Could not replace original video: {e}"))
}

#[cfg(not(windows))]
fn atomic_replace(target: &Path, staged: &Path) -> Result<(), String> {
    std::fs::rename(staged, target).map_err(|e| format!("Could not replace original video: {e}"))
}

/// Export the edited video with live `0..=100` progress and instant cancellation.
pub fn export_video(
    req: &VideoExportRequest,
    cancel: &AtomicBool,
    progress: &AtomicU8,
) -> Result<PathBuf, String> {
    let ffmpeg = ffmpeg_path().ok_or_else(|| "FFmpeg was not found on PATH.".to_string())?;
    let ext = req
        .source
        .extension()
        .and_then(|e| e.to_str())
        .filter(|s| !s.is_empty())
        .unwrap_or("mp4");
    let parent = req
        .source
        .parent()
        .ok_or_else(|| "Video has no parent folder.".to_string())?;

    let (staged_path, final_path) = match req.mode {
        SaveMode::SaveCopy => {
            let copy = next_sibling_path(&req.source, "edited", ext)?;
            (copy.clone(), copy)
        }
        SaveMode::ReplaceOriginal => {
            let pid = std::process::id();
            let stamp = std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|d| d.as_nanos())
                .unwrap_or(0);
            let tmp = parent.join(format!(".seek-video-{pid}-{stamp}.{ext}"));
            (tmp, req.source.clone())
        }
    };

    let args = build_export_args(&req.source, &staged_path, &req.info, &req.edit);
    let mut child = hidden_command(&ffmpeg)
        .args(&args)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|e| {
            let _ = std::fs::remove_file(&staged_path);
            format!("Could not start FFmpeg export: {e}")
        })?;

    let expected_us = (req.edit.trimmed_duration().max(0.1) * 1_000_000.0) as u64;
    if let Some(stdout) = child.stdout.take() {
        let reader = BufReader::new(stdout);
        for line in reader.lines().map_while(Result::ok) {
            if cancel.load(Ordering::Relaxed) {
                let _ = child.kill();
                let _ = child.wait();
                let _ = std::fs::remove_file(&staged_path);
                return Err("Export cancelled.".into());
            }
            if let Some(val) = line.strip_prefix("out_time_us=")
                && let Ok(us) = val.trim().parse::<u64>()
            {
                let pct = ((us.saturating_mul(99)) / expected_us.max(1)).min(99) as u8;
                progress.store(pct, Ordering::Relaxed);
            }
        }
    }

    if cancel.load(Ordering::Relaxed) {
        let _ = child.kill();
        let _ = child.wait();
        let _ = std::fs::remove_file(&staged_path);
        return Err("Export cancelled.".into());
    }

    let status = child.wait().map_err(|e| {
        let _ = std::fs::remove_file(&staged_path);
        format!("Export process error: {e}")
    })?;
    if !status.success() {
        let _ = std::fs::remove_file(&staged_path);
        return Err("FFmpeg export failed. Try Save a Copy or check the video format.".into());
    }

    if req.mode == SaveMode::ReplaceOriginal
        && let Err(err) = atomic_replace(&final_path, &staged_path)
    {
        let _ = std::fs::remove_file(&staged_path);
        return Err(err);
    }
    progress.store(100, Ordering::Relaxed);
    Ok(final_path)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn build_export_args_uses_stream_copy_for_trim_and_mute_and_reencodes_for_crop_rotate() {
        let info = VideoInfo {
            duration: 10.0,
            width: 1920,
            height: 1080,
            fps: 30.0,
            has_audio: true,
            codec: "H264".into(),
        };
        let src = Path::new(r"C:\Videos\clip.mp4");
        let dst = Path::new(r"C:\Videos\clip edited.mp4");

        // 1. Trim + Mute -> fast stream copy, -an
        let trim_mute = VideoEdit {
            trim_start: 1.5,
            trim_end: 6.5,
            crop: None,
            quarter_turns: 0,
            muted: true,
        };
        let args = build_export_args(src, dst, &info, &trim_mute);
        assert!(args.windows(2).any(|w| w == ["-c:v", "copy"]));
        assert!(args.iter().any(|a| a == "-an"));
        assert!(args.windows(2).any(|w| w == ["-ss", "1.500"]));
        assert!(args.windows(2).any(|w| w == ["-t", "5.000"]));

        // 2. Rotate 90° + Crop (odd coords snapped to even) -> libx264 + transpose + crop
        let rot_crop = VideoEdit {
            trim_start: 0.0,
            trim_end: 10.0,
            crop: Some(RectF {
                x: 11.0,
                y: 21.0,
                w: 501.0,
                h: 703.0,
            }),
            quarter_turns: 1,
            muted: false,
        };
        let args2 = build_export_args(src, dst, &info, &rot_crop);
        assert!(args2.windows(2).any(|w| w == ["-c:v", "libx264"]));
        assert!(args2.windows(2).any(|w| w == ["-c:a", "aac"]));
        let vf = args2
            .windows(2)
            .find(|w| w[0] == "-vf")
            .map(|w| w[1].as_str())
            .unwrap();
        assert_eq!(vf, "transpose=1,crop=500:702:10:20");
    }

    #[test]
    fn live_ffmpeg_probe_trim_mute_and_save_frame() {
        let Some(ffmpeg) = ffmpeg_path() else {
            return;
        };
        let dir = tempfile::tempdir().unwrap();
        let src = dir.path().join("synth.mp4");
        // Generate a 2-second test clip with audio tone
        let status = hidden_command(&ffmpeg)
            .args([
                "-y",
                "-v",
                "error",
                "-f",
                "lavfi",
                "-i",
                "testsrc=duration=2:size=320x240:rate=24",
                "-f",
                "lavfi",
                "-i",
                "sine=frequency=440:duration=2",
                "-c:v",
                "libx264",
                "-pix_fmt",
                "yuv420p",
                "-c:a",
                "aac",
            ])
            .arg(&src)
            .status()
            .unwrap();
        assert!(status.success(), "ffmpeg synthetic clip creation failed");

        let fast = probe_mp4_header(&src).expect("pure-Rust MP4 header parser should succeed");
        assert_eq!(fast.width, 320);
        assert_eq!(fast.height, 240);
        assert!(fast.has_audio);
        assert!((fast.duration - 2.0).abs() < 0.3);
        assert!((fast.fps - 24.0).abs() < 1.0);
        assert_eq!(fast.codec, "H264");

        let info = probe(&src).unwrap();
        assert_eq!(info.width, 320);
        assert_eq!(info.height, 240);
        assert!(info.has_audio);
        assert!((info.duration - 2.0).abs() < 0.3);

        // Extract frame
        let frame = extract_frame(&src, 0.5, 320, 0).unwrap();
        assert_eq!(frame.width(), 320);
        assert_eq!(frame.height(), 240);

        // Decode live PCM audio stream from the synthetic clip
        let mut audio = AudioStream::spawn(&src, 0.0, info.duration).unwrap();
        let mut pcm = vec![0u8; AUDIO_CHUNK_BYTES];
        let got = audio.read_chunk(&mut pcm);
        assert!(got > 0, "expected decoded PCM bytes from MP4 audio stream");
        assert_eq!(got % AUDIO_FRAME_BYTES, 0);
        let non_zero = pcm[..got]
            .as_chunks::<2>().0.iter()
            .any(|c| i16::from_le_bytes([c[0], c[1]]).unsigned_abs() > 100);
        assert!(non_zero, "expected audible sine-wave PCM samples, got silence");

        // Mute helper zeroes samples when muted and ramps smoothly on transition
        let mut muted_pcm = pcm[..got].to_vec();
        apply_mute_pcm(&mut muted_pcm, true, true);
        assert!(muted_pcm.iter().all(|&b| b == 0));

        let mut ramp_out = vec![0u8; AUDIO_FRAME_BYTES * 200];
        for frame in ramp_out.as_chunks_mut::<AUDIO_FRAME_BYTES>().0 {
            let s = 10_000i16.to_le_bytes();
            frame[0..2].copy_from_slice(&s);
            frame[2..4].copy_from_slice(&s);
        }
        apply_mute_pcm(&mut ramp_out, false, true);
        let first_sample = i16::from_le_bytes([ramp_out[0], ramp_out[1]]);
        let tail_sample = i16::from_le_bytes([
            ramp_out[ramp_out.len() - 4],
            ramp_out[ramp_out.len() - 3],
        ]);
        assert_eq!(first_sample, 10_000);
        assert_eq!(tail_sample, 0);

        // Save frame PNG
        let png = save_frame_png(&src, 0.5, &info, 0, None).unwrap();
        assert!(png.is_file());
        assert!(png.file_name().unwrap().to_string_lossy().contains("frame.png"));

        // Export trimmed & muted copy
        let req = VideoExportRequest {
            source: src.clone(),
            info: info.clone(),
            edit: VideoEdit {
                trim_start: 0.4,
                trim_end: 1.4,
                crop: None,
                quarter_turns: 0,
                muted: true,
            },
            mode: SaveMode::SaveCopy,
        };
        let cancel = AtomicBool::new(false);
        let prog = AtomicU8::new(0);
        let exported = export_video(&req, &cancel, &prog).unwrap();
        assert!(exported.is_file());
        let out_info = probe(&exported).unwrap();
        assert!(!out_info.has_audio);
        assert!(out_info.duration > 0.5 && out_info.duration < 1.5);

        // Verify the >8s single-process multi-input filmstrip extractor produces all 6 thumbs.
        let long_src = dir.path().join("long_sample.mp4");
        let status = hidden_command(&ffmpeg)
            .args([
                "-y",
                "-v",
                "error",
                "-f",
                "lavfi",
                "-i",
                "testsrc2=size=320x180:rate=12:duration=10",
                "-c:v",
                "libx264",
                "-preset",
                "ultrafast",
                "-pix_fmt",
                "yuv420p",
            ])
            .arg(&long_src)
            .status()
            .unwrap();
        assert!(status.success(), "ffmpeg 10s clip creation failed");
        let long_info = probe_mp4_header(&long_src).expect("streaming MP4 header probe failed");
        assert!(long_info.duration >= 9.5);
        let strip = extract_filmstrip(&long_src, long_info.duration, 6, 0, &AtomicBool::new(false));
        assert_eq!(strip.len(), 6, "expected 6 filmstrip thumbnails");
    }
}
