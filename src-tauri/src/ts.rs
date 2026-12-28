//! Riunisce segmenti MPEG-TS in un unico file continuo: un video e un audio, anche se
//! arrivano da due flussi separati, con tempi che non saltano quando inizia una pubblicità.
use std::collections::HashMap;

const PACKET: usize = 188;
const PMT: u16 = 0x1000;
const VIDEO: u16 = 0x100;
const AUDIO: u16 = 0x101;
const CLOCK: u16 = 0x102;
const WRAP: i64 = 1 << 33;
/// Un salto più lungo di così non è un segmento perso: è un altro contenuto.
const JUMP: i64 = 10 * 90_000;

#[derive(Default)]
pub struct Muxer {
    /// Fine di ciò che è già scritto, a 90 kHz.
    end: Option<i64>,
    offset: i64,
    counters: HashMap<u16, u8>,
}

struct Track {
    pid: u16,
    kind: u8,
    descriptors: Vec<u8>,
}

struct Program {
    clock: u16,
    video: Option<Track>,
    audio: Option<Track>,
}

struct Piece {
    pid: u16,
    clock: bool,
    /// Istante del blocco a cui appartiene; niente prima del primo blocco.
    at: Option<i64>,
    data: [u8; PACKET],
}

impl Muxer {
    pub fn segment(&mut self, main: &[u8], extra: Option<&[u8]>, new_content: bool) -> Result<Vec<u8>, String> {
        let program = program(main)?;
        let mut audio = program.audio;
        let mut clock = program.clock;
        let mut pieces = split(main, program.video.as_ref().map(|t| t.pid), audio.as_ref().filter(|_| extra.is_none()).map(|t| t.pid), clock);
        if let Some(extra) = extra {
            let other = self::program(extra)?;
            let track = other.audio.ok_or("Manca l'audio")?;
            let sound = split(extra, None, Some(track.pid), if program.video.is_some() { 0x1fff } else { other.clock });
            if program.video.is_none() { clock = other.clock; }
            audio = Some(track);
            pieces = merge(pieces, sound);
        }
        let Some(first) = pieces.iter().filter_map(|p| p.at).min_by_key(|t| signed(t - pieces.iter().find_map(|p| p.at).unwrap_or(0))) else {
            return Err("Il segmento non contiene audio o video".into());
        };
        let end = self.end.unwrap_or(90_000);
        if self.end.is_none() || new_content || signed(first + self.offset - end).abs() > JUMP {
            self.offset = end - first;
        }
        let clock_out = if program.video.as_ref().is_some_and(|t| t.pid == clock) { VIDEO } else if audio.as_ref().is_some_and(|t| t.pid == clock) { AUDIO } else { CLOCK };
        let mut out = Vec::with_capacity(main.len() + extra.map_or(0, <[u8]>::len) + 2 * PACKET);
        self.table(&mut out, 0, &[0x00, 0xb0, 13, 0, 1, 0xc1, 0, 0, 0, 1, 0xe0 | (PMT >> 8) as u8, PMT as u8]);
        self.table(&mut out, PMT, &pmt(clock_out, program.video.as_ref(), audio.as_ref()));
        let mut last = end;
        for mut p in pieces {
            if let Some(at) = p.at { last = last.max(end + signed(at + self.offset - end)); }
            retime(&mut p.data, self.offset);
            self.number(&mut p.data, if p.clock { CLOCK } else { p.pid });
            out.extend_from_slice(&p.data);
        }
        // Un fotogramma dopo l'ultimo istante visto.
        self.end = Some(last + 3000);
        Ok(out)
    }

    /// Assegna il PID e il contatore di continuità.
    fn number(&mut self, packet: &mut [u8; PACKET], pid: u16) {
        let count = self.counters.entry(pid).or_insert(15);
        if packet[3] & 0x10 != 0 { *count = (*count + 1) & 15; }
        packet[1] = (packet[1] & 0xe0) | (pid >> 8) as u8;
        packet[2] = pid as u8;
        packet[3] = (packet[3] & 0xf0) | *count;
    }

    fn table(&mut self, out: &mut Vec<u8>, pid: u16, section: &[u8]) {
        let mut packet = [0xff; PACKET];
        packet[..5].copy_from_slice(&[0x47, 0x40, 0, 0x10, 0]);
        packet[5..5 + section.len()].copy_from_slice(section);
        packet[5 + section.len()..9 + section.len()].copy_from_slice(&crc(section).to_be_bytes());
        self.number(&mut packet, pid);
        out.extend_from_slice(&packet);
    }
}

/// Differenza tra due istanti a 33 bit, che ripartono da zero ogni 26 ore.
fn signed(delta: i64) -> i64 {
    (delta + WRAP / 2).rem_euclid(WRAP) - WRAP / 2
}

fn packets(data: &[u8]) -> impl Iterator<Item = &[u8; PACKET]> {
    data.chunks_exact(PACKET).filter_map(|p| p.try_into().ok()).filter(|p: &&[u8; PACKET]| p[0] == 0x47)
}

fn pid(p: &[u8; PACKET]) -> u16 {
    u16::from(p[1] & 0x1f) << 8 | u16::from(p[2])
}

/// Inizio dei dati nel pacchetto.
fn payload(p: &[u8; PACKET]) -> Option<usize> {
    let start = if p[3] & 0x20 != 0 { 5 + p[4] as usize } else { 4 };
    (p[3] & 0x10 != 0 && start < PACKET).then_some(start)
}

fn section(data: &[u8], id: u16) -> Option<Vec<u8>> {
    let mut out: Vec<u8> = Vec::new();
    for p in packets(data).filter(|p| pid(p) == id) {
        let Some(mut at) = payload(p) else { continue };
        if p[1] & 0x40 != 0 {
            if !out.is_empty() { break }
            at += 1 + p[at] as usize;
        } else if out.is_empty() { continue }
        out.extend_from_slice(p.get(at..)?);
        if let [_, a, b, ..] = out[..] {
            let len = 3 + (usize::from(a & 0x0f) << 8 | usize::from(b));
            if out.len() >= len { out.truncate(len); return Some(out) }
        }
    }
    None
}

fn program(data: &[u8]) -> Result<Program, String> {
    if data.first() != Some(&0x47) || data.get(PACKET).is_some_and(|b| *b != 0x47) {
        return Err("Il formato di questo canale non si può registrare".into());
    }
    let read = || {
        let pat = section(data, 0)?;
        let entry = pat.get(8..pat.len().checked_sub(4)?)?.chunks_exact(4).find(|e| e[0] != 0 || e[1] != 0)?;
        let pmt = section(data, u16::from(entry[2] & 0x1f) << 8 | u16::from(entry[3]))?;
        let word = |at: usize| Some(u16::from(*pmt.get(at)?) << 8 | u16::from(*pmt.get(at + 1)?));
        let mut out = Program { clock: word(8)? & 0x1fff, video: None, audio: None };
        let (mut at, end) = (12 + (word(10)? & 0x0fff) as usize, pmt.len().checked_sub(4)?);
        while at + 5 <= end {
            let len = (word(at + 3)? & 0x0fff) as usize;
            let track = Track { kind: pmt[at], pid: word(at + 1)? & 0x1fff, descriptors: pmt.get(at + 5..at + 5 + len)?.to_vec() };
            at += 5 + len;
            // 0x06 è generico: è audio solo se lo dicono i descrittori AC-3 (6a, 7a).
            let private_audio = track.kind == 6 && matches!(track.descriptors.first(), Some(0x6a | 0x7a));
            match track.kind {
                0x01 | 0x02 | 0x1b | 0x24 => out.video = out.video.or(Some(track)),
                0x03 | 0x04 | 0x0f | 0x11 | 0x81 | 0x87 => out.audio = out.audio.or(Some(track)),
                _ if private_audio => out.audio = out.audio.or(Some(track)),
                _ => {}
            }
        }
        (out.video.is_some() || out.audio.is_some()).then_some(out)
    };
    read().ok_or_else(|| "Il formato di questo canale non si può registrare".into())
}

fn pmt(clock: u16, video: Option<&Track>, audio: Option<&Track>) -> Vec<u8> {
    let mut out = vec![0x02, 0xb0, 0, 0, 1, 0xc1, 0, 0, 0xe0 | (clock >> 8) as u8, clock as u8, 0xf0, 0];
    for (track, pid) in [(video, VIDEO), (audio, AUDIO)] {
        let Some(t) = track else { continue };
        // Deve stare tutto in un pacchetto.
        let d = if t.descriptors.len() < 60 { &t.descriptors[..] } else { &[] };
        out.extend([t.kind, 0xe0 | (pid >> 8) as u8, pid as u8, 0xf0, d.len() as u8]);
        out.extend(d);
    }
    out[2] = (out.len() + 4 - 3) as u8;
    out
}

fn split(data: &[u8], video: Option<u16>, audio: Option<u16>, clock: u16) -> Vec<Piece> {
    let mut at: HashMap<u16, i64> = HashMap::new();
    packets(data).filter_map(|p| {
        let id = pid(p);
        let out = if Some(id) == video { VIDEO } else if Some(id) == audio { AUDIO } else if id == clock { CLOCK } else { return None };
        let mut data = *p;
        if out == CLOCK {
            // Se il flusso dell'orologio non si registra, se ne tiene solo l'orologio.
            if p[3] & 0x20 == 0 || p[4] < 7 || p[5] & 0x10 == 0 { return None }
            data[3] = (data[3] & 0xc0) | 0x20;
            data[1] &= 0x1f;
            data[4] = 183;
            data[12..].fill(0xff);
            data[5] = 0x10;
        } else if let Some(t) = times(p).last() {
            at.insert(id, stamp(p, *t));
        }
        Some(Piece { pid: out, clock: out == CLOCK, at: at.get(&id).copied(), data })
    }).collect()
}

/// Inserisce l'audio tra i pacchetti del video seguendo i tempi.
fn merge(main: Vec<Piece>, sound: Vec<Piece>) -> Vec<Piece> {
    let mut out = Vec::with_capacity(main.len() + sound.len());
    let mut sound = sound.into_iter().peekable();
    for p in main {
        if let Some(at) = p.at {
            while let Some(s) = sound.next_if(|s| s.at.is_none_or(|t| signed(t - at) <= 0)) { out.push(s) }
        }
        out.push(p);
    }
    out.extend(sound);
    out
}

/// Posizioni di PTS e DTS nel pacchetto, se vi inizia un blocco.
fn times(p: &[u8; PACKET]) -> Vec<usize> {
    let Some(at) = payload(p).filter(|at| p[1] & 0x40 != 0 && at + 19 <= PACKET && p[*at..at + 3] == [0, 0, 1]) else { return vec![] };
    match p[at + 7] >> 6 { 2 => vec![at + 9], 3 => vec![at + 9, at + 14], _ => vec![] }
}

fn stamp(p: &[u8; PACKET], at: usize) -> i64 {
    let b = |i: usize| i64::from(p[at + i]);
    (b(0) >> 1 & 7) << 30 | b(1) << 22 | (b(2) >> 1) << 15 | b(3) << 7 | b(4) >> 1
}

fn retime(p: &mut [u8; PACKET], offset: i64) {
    for at in times(p) {
        let t = (stamp(p, at) + offset).rem_euclid(WRAP);
        p[at] = (p[at] & 0xf0) | (t >> 30 << 1) as u8 | 1;
        p[at + 1] = (t >> 22) as u8;
        p[at + 2] = (t >> 15 << 1) as u8 | 1;
        p[at + 3] = (t >> 7) as u8;
        p[at + 4] = (t << 1) as u8 | 1;
    }
    if p[3] & 0x20 != 0 && p[4] >= 7 && p[5] & 0x10 != 0 {
        let b = |i: usize| i64::from(p[i]);
        let t = ((b(6) << 25 | b(7) << 17 | b(8) << 9 | b(9) << 1 | b(10) >> 7) + offset).rem_euclid(WRAP);
        for (i, shift) in [(6, 25), (7, 17), (8, 9), (9, 1)] { p[i] = (t >> shift) as u8; }
        p[10] = (p[10] & 0x7f) | (t << 7) as u8;
    }
}

fn crc(data: &[u8]) -> u32 {
    data.iter().fold(u32::MAX, |crc, b| (0..8).fold(crc ^ u32::from(*b) << 24, |c, _| if c >> 31 == 1 { c << 1 ^ 0x04c1_1db7 } else { c << 1 }))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Un segmento con una sola traccia e un blocco per ogni istante.
    fn segment(kind: u8, id: u16, at: &[i64]) -> Vec<u8> {
        let mut m = Muxer::default();
        let mut out = Vec::new();
        m.table(&mut out, 0, &[0x00, 0xb0, 13, 0, 1, 0xc1, 0, 0, 0, 1, 0xe0 | (PMT >> 8) as u8, PMT as u8]);
        m.table(&mut out, PMT, &[0x02, 0xb0, 18, 0, 1, 0xc1, 0, 0, 0xe0 | (id >> 8) as u8, id as u8, 0xf0, 0, kind, 0xe0 | (id >> 8) as u8, id as u8, 0xf0, 0]);
        for t in at {
            let mut p = [0xaa; PACKET];
            p[..13].copy_from_slice(&[0x47, 0x40, 0, 0x10, 0, 0, 1, 0xe0, 0, 0, 0x80, 0x80, 5]);
            p[13..18].copy_from_slice(&[0x21, 0, 1, 0, 1]);
            retime(&mut p, *t);
            m.number(&mut p, id);
            out.extend(p);
        }
        out
    }

    fn read(data: &[u8], id: u16) -> Vec<i64> {
        packets(data).filter(|p| pid(p) == id).flat_map(|p| times(p).into_iter().map(|t| stamp(p, t))).collect()
    }

    #[test]
    fn joins_separate_audio_and_closes_time_jumps() {
        let mut m = Muxer::default();
        // Stesso PID nei due flussi, e tempi vicini al giro dei 33 bit.
        let near = WRAP - 3000;
        let a = m.segment(&segment(0x1b, 0x100, &[near, near + 3000, near + 6000]), Some(&segment(0x0f, 0x100, &[near + 100, near + 4000])), false).unwrap();
        assert_eq!(read(&a, VIDEO), [90_000, 93_000, 96_000]);
        assert_eq!(read(&a, AUDIO), [90_100, 94_000]);
        let order: Vec<u16> = packets(&a).map(pid).collect();
        assert_eq!(order, [0, PMT, VIDEO, AUDIO, VIDEO, AUDIO, VIDEO]);
        // La pubblicità riparte da un altro tempo: il file continua senza buchi.
        let b = m.segment(&segment(0x1b, 0x44, &[5_000_000, 5_003_000]), Some(&segment(0x0f, 0x45, &[5_000_000])), true).unwrap();
        assert_eq!(read(&b, VIDEO), [99_000, 102_000]);
        assert_eq!(read(&b, AUDIO), [99_000]);
        let p = program(&b).unwrap();
        assert_eq!((p.video.unwrap().pid, p.audio.unwrap().kind), (VIDEO, 0x0f));
        let pat = section(&b, 0).unwrap();
        assert_eq!(crc(&pat), 0);
        assert!(m.segment(b"ID3 non e' un flusso TS", None, false).is_err());
    }
}
