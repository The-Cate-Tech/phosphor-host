// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Dennis Walter Godowsky
//! Videos. They aren't converted: a file is accepted when browsers can already play it.
//! What's hidden inside is wiped in place: descriptions (which hold the GPS position),
//! and whole hidden tracks, such as an action camera's or drone's position log.

use std::fs::File;
use std::io::{Read, Seek, SeekFrom, Write};
use std::path::Path;

pub struct Video {
    pub seconds: u64,
    /// "h264", "hevc", "av1" or "vp9"
    pub codec: &'static str,
}

const NOT: &str = "That file isn't an MP4 video this site can read. A video from a phone's camera should work.";
const DAMAGED: &str = "That video is damaged, or not finished uploading.";

#[derive(Clone, Copy)]
struct Atom {
    kind: [u8; 4],
    /// Where the whole box starts, where its content starts, where it ends.
    start: usize,
    body: usize,
    end: usize,
}

fn be32(b: &[u8], at: usize) -> Option<u32> {
    Some(u32::from_be_bytes(b.get(at..at.checked_add(4)?)?.try_into().ok()?))
}

fn be64(b: &[u8], at: usize) -> Option<u64> {
    Some(u64::from_be_bytes(b.get(at..at.checked_add(8)?)?.try_into().ok()?))
}

fn children(b: &[u8], from: usize, to: usize) -> Result<Vec<Atom>, String> {
    let (mut at, mut out) = (from, vec![]);
    // QuickTime may end a list with four zero bytes.
    while at + 8 <= to {
        let size = be32(b, at).ok_or(DAMAGED)? as u64;
        let (head, size) = match size {
            1 => (16, be64(b, at + 8).ok_or(DAMAGED)?),
            0 => (8, (to - at) as u64),
            s => (8, s),
        };
        let end = (at as u64).checked_add(size).filter(|e| *e <= to as u64 && size >= head).ok_or(DAMAGED)? as usize;
        out.push(Atom { kind: b[at + 4..at + 8].try_into().expect("four"), start: at, body: at + head as usize, end });
        if out.len() > 10_000 {
            return Err(DAMAGED.into());
        }
        at = end;
    }
    Ok(out)
}

fn find(b: &[u8], a: &Atom, path: &[&[u8; 4]]) -> Option<Atom> {
    let mut a = *a;
    for want in path {
        a = children(b, a.body, a.end).ok()?.into_iter().find(|c| &&c.kind == want)?;
    }
    Some(a)
}

fn wipe(b: &mut [u8], a: &Atom) {
    b[a.start + 4..a.start + 8].copy_from_slice(b"free");
    b[a.body..a.end].fill(0);
}

/// Every stretch of the file that belongs to a track: (offset, length).
fn chunks(b: &[u8], trak: &Atom) -> Option<Vec<(u64, u64)>> {
    let stbl = find(b, trak, &[b"mdia", b"minf", b"stbl"])?;
    let (stsz, stsc) = (find(b, &stbl, &[b"stsz"])?, find(b, &stbl, &[b"stsc"])?);
    let (offsets, wide) = match find(b, &stbl, &[b"stco"]) {
        Some(a) => (a, false),
        None => (find(b, &stbl, &[b"co64"])?, true),
    };
    let same = be32(b, stsz.body + 4)? as u64;
    let samples = be32(b, stsz.body + 8)? as usize;
    let runs: Vec<(u32, u32)> =
        (0..be32(b, stsc.body + 4)? as usize).map_while(|i| Some((be32(b, stsc.body + 8 + i * 12)?, be32(b, stsc.body + 12 + i * 12)?))).collect();
    let count = be32(b, offsets.body + 4)? as usize;
    let (mut out, mut sample, mut run) = (vec![], 0usize, 0usize);
    for i in 0..count {
        let at = if wide { be64(b, offsets.body + 8 + i * 8)? } else { be32(b, offsets.body + 8 + i * 4)? as u64 };
        while run + 1 < runs.len() && runs[run + 1].0 as usize <= i + 1 {
            run += 1;
        }
        let mut len = 0u64;
        for _ in 0..runs.get(run)?.1 {
            if sample >= samples {
                break;
            }
            len += if same > 0 { same } else { be32(b, stsz.body + 12 + sample * 4)? as u64 };
            sample += 1;
        }
        out.push((at, len));
    }
    Some(out)
}

/// Check a video and clean it, in place.
pub fn clean(path: &Path) -> Result<Video, String> {
    let io = |e: std::io::Error| format!("The video couldn't be read: {e}");
    let mut f = File::options().read(true).write(true).open(path).map_err(io)?;
    let total = f.metadata().map_err(io)?.len();
    let (mut at, mut moov, mut first) = (0u64, None, true);
    let mut steps = 0;
    while at < total {
        steps += 1;
        let mut h = [0u8; 16];
        if total - at < 8 || steps > 10_000 {
            return Err(if first { NOT } else { DAMAGED }.into());
        }
        f.seek(SeekFrom::Start(at)).map_err(io)?;
        let n = 16.min(total - at) as usize;
        f.read_exact(&mut h[..n]).map_err(io)?;
        let kind: [u8; 4] = h[4..8].try_into().expect("four");
        if first && &kind != b"ftyp" {
            return Err(NOT.into());
        }
        first = false;
        let small = u32::from_be_bytes(h[..4].try_into().expect("four")) as u64;
        let (head, size) = match small {
            1 => (16, u64::from_be_bytes(h[8..].try_into().expect("eight"))),
            0 => (8, total - at),
            s => (8, s),
        };
        if size < head || at.checked_add(size).is_none_or(|e| e > total) {
            return Err(DAMAGED.into());
        }
        match &kind {
            b"moov" if moov.is_none() => {
                if size > 64 << 20 {
                    return Err(DAMAGED.into());
                }
                moov = Some((at + head, (size - head) as usize));
            }
            b"ftyp" | b"mdat" => {}
            b"moof" => return Err("This kind of MP4 (fragmented) isn't supported yet. A video straight from a phone's camera should work.".into()),
            // Anything else isn't needed for playing, and may say where it was filmed.
            _ => {
                f.seek(SeekFrom::Start(at + 4)).map_err(io)?;
                f.write_all(b"free").map_err(io)?;
                zero(&mut f, at + head, size - head).map_err(io)?;
            }
        }
        at += size;
    }
    let (from, len) = moov.ok_or(NOT)?;
    let mut b = vec![0u8; len];
    f.seek(SeekFrom::Start(from)).map_err(io)?;
    f.read_exact(&mut b).map_err(io)?;

    let mut out: Option<Video> = None;
    let mut secret = vec![];
    for a in children(&b, 0, len)? {
        match &a.kind {
            b"mvhd" => {}
            b"trak" => {
                let hdlr = find(&b, &a, &[b"mdia", b"hdlr"]).ok_or(DAMAGED)?;
                let handler = b.get(hdlr.body + 8..hdlr.body + 12).ok_or(DAMAGED)?.to_vec();
                if handler != b"vide" && handler != b"soun" {
                    secret.extend(chunks(&b, &a).ok_or(DAMAGED)?);
                    wipe(&mut b, &a);
                    continue;
                }
                if handler == b"vide" && out.is_none() {
                    let mdhd = find(&b, &a, &[b"mdia", b"mdhd"]).ok_or(DAMAGED)?;
                    let (scale, duration) = if b.get(mdhd.body) == Some(&1) {
                        (be32(&b, mdhd.body + 20).ok_or(DAMAGED)?, be64(&b, mdhd.body + 24).ok_or(DAMAGED)?)
                    } else {
                        (be32(&b, mdhd.body + 12).ok_or(DAMAGED)?, be32(&b, mdhd.body + 16).ok_or(DAMAGED)? as u64)
                    };
                    let stsd = find(&b, &a, &[b"mdia", b"minf", b"stbl", b"stsd"]).ok_or(DAMAGED)?;
                    let codec = match b.get(stsd.body + 12..stsd.body + 16).ok_or(DAMAGED)? {
                        b"avc1" | b"avc3" => "h264",
                        b"hvc1" | b"hev1" | b"dvh1" | b"dvhe" => "hevc",
                        b"av01" => "av1",
                        b"vp09" => "vp9",
                        _ => {
                            return Err(
                                "Browsers can't play the format inside that video. Set the camera to H.264 (often called \"most compatible\")."
                                    .into(),
                            )
                        }
                    };
                    if scale == 0 || duration == 0 {
                        return Err(DAMAGED.into());
                    }
                    out = Some(Video { seconds: duration.div_ceil(scale as u64), codec });
                }
                // The handler's free-text name can hold the camera's name; the rest is needed.
                let keep = (hdlr.body + 24).min(hdlr.end);
                b[keep..hdlr.end].fill(0);
                for (parent, inner) in [(Some(a), true), (find(&b, &a, &[b"mdia"]), false), (find(&b, &a, &[b"mdia", b"minf"]), false)] {
                    let Some(p) = parent else { continue };
                    for c in children(&b, p.body, p.end)? {
                        if [b"udta", b"meta", b"uuid"].contains(&&c.kind) || (inner && !is_track_part(&c.kind)) {
                            wipe(&mut b, &c);
                        }
                    }
                }
            }
            b"mvex" => return Err("This kind of MP4 (fragmented) isn't supported yet.".into()),
            _ => wipe(&mut b, &a),
        }
    }
    let out = out.ok_or("There's no picture in that video.")?;
    for (at, len) in secret {
        if at.checked_add(len).is_none_or(|e| e > total) {
            return Err(DAMAGED.into());
        }
        // A table that points a hidden track back into the header would undo the cleaning below;
        // the header is written last, so it always wins.
        zero(&mut f, at, len).map_err(io)?;
    }
    f.seek(SeekFrom::Start(from)).map_err(io)?;
    f.write_all(&b).map_err(io)?;
    f.sync_all().map_err(io)?;
    Ok(out)
}

fn is_track_part(k: &[u8; 4]) -> bool {
    [b"tkhd", b"mdia", b"edts", b"tref", b"tapt", b"clef"].contains(&k)
}

fn zero(f: &mut File, at: u64, mut len: u64) -> std::io::Result<()> {
    f.seek(SeekFrom::Start(at))?;
    let empty = [0u8; 65536];
    while len > 0 {
        let n = len.min(65536) as usize;
        f.write_all(&empty[..n])?;
        len -= n as u64;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn atom(kind: &[u8; 4], body: &[u8]) -> Vec<u8> {
        let mut v = ((body.len() + 8) as u32).to_be_bytes().to_vec();
        v.extend(kind);
        v.extend(body);
        v
    }

    fn track(handler: &[u8; 4], codec: &[u8; 4], at: u32, len: u32) -> Vec<u8> {
        let w = |v: &[u32]| v.iter().flat_map(|x| x.to_be_bytes()).collect::<Vec<u8>>();
        let mut hdlr = w(&[0, 0]);
        hdlr.extend(handler);
        hdlr.extend(w(&[0, 0, 0]));
        hdlr.extend(b"SECRET-CAMERA\0");
        let mut stsd = w(&[0, 1, 16]);
        stsd.extend(codec);
        stsd.extend(w(&[0, 0]));
        let stbl =
            [atom(b"stsd", &stsd), atom(b"stsc", &w(&[0, 1, 1, 1, 1])), atom(b"stsz", &w(&[0, len, 1])), atom(b"stco", &w(&[0, 1, at]))].concat();
        let minf = atom(b"minf", &atom(b"stbl", &stbl));
        let mdia = [atom(b"mdhd", &w(&[0, 0, 0, 1000, 95_500, 0])), atom(b"hdlr", &hdlr), minf].concat();
        atom(b"trak", &[atom(b"tkhd", &[0; 84]), atom(b"mdia", &mdia), atom(b"udta", b"SECRET-TRACK")].concat())
    }

    fn movie(codec: &[u8; 4]) -> Vec<u8> {
        let start = [atom(b"ftyp", b"isom\0\0\0\0isom"), atom(b"mdat", b"PICTURESSECRET-GPS")].concat();
        let p = (start.len() - 18) as u32;
        let moov = [
            atom(b"mvhd", &[0; 100]),
            track(b"vide", codec, p, 8),
            track(b"meta", b"gpmd", p + 8, 10),
            atom(b"udta", b"SECRET-PLACE +36.12-078.6"),
            atom(b"meta", b"SECRET-META"),
        ]
        .concat();
        [start, atom(b"moov", &moov), atom(b"uuid", b"SECRET-XMP")].concat()
    }

    fn try_it(name: &str, b: &[u8]) -> (Result<Video, String>, Vec<u8>) {
        let p = std::env::temp_dir().join(format!("phosphor-host-{}-{name}.mp4", std::process::id()));
        std::fs::write(&p, b).unwrap();
        let r = clean(&p);
        let after = std::fs::read(&p).unwrap();
        std::fs::remove_file(p).unwrap();
        (r, after)
    }

    #[test]
    fn hidden_details_are_wiped() {
        let before = movie(b"avc1");
        let (r, after) = try_it("ok", &before);
        let v = r.unwrap();
        assert_eq!((v.seconds, v.codec), (96, "h264"));
        assert_eq!(before.len(), after.len());
        assert!(after.windows(8).any(|w| w == b"PICTURES"));
        assert!(!after.windows(6).any(|w| w == b"SECRET"));
    }

    #[test]
    fn broken_files_never_crash() {
        let good = movie(b"avc1");
        assert!(try_it("codec", &movie(b"mp4v")).0.is_err());
        for i in 0..good.len() {
            let _ = try_it("cut", &good[..i]);
            for v in [0u8, 1, 0x7F, 0xFF] {
                let mut b = good.clone();
                b[i] = v;
                let _ = try_it("bits", &b);
            }
        }
    }
}
