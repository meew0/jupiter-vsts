//! Writes the current kit as a Bitwig Studio preset: a Drum Machine with one Sampler per slot.
//!
//! Bitwig's preset format is undocumented. Rather than build one from nothing, this parses a
//! template that Bitwig itself saved (a Drum Machine with eight default Samplers), patches the
//! values Taygete knows how to translate, and writes it back with the samples attached.
//! Everything that is not understood is carried through untouched.
//!
//! Format notes (BtWg v3, binary): a 42 character ASCII header holding the offsets of the body
//! and of the attached zip, a string-keyed `meta` block, 5000 spaces, a newline, the body (a
//! tree of objects with numeric class and field ids), then a plain zip with the sample files.
//! Objects are numbered in the order they appear and can be referenced by that number.

use std::collections::HashMap;
use std::path::Path;

use crate::library::SampleData;
use crate::model::*;

/// A Drum Machine preset saved by Bitwig Studio 6.1, without its attached samples and with
/// personal details blanked (see `tools/bwpreset/make_template.py`).
const TEMPLATE: &[u8] = include_bytes!("../assets/bitwig_drum_machine_template.bin");
/// An EQ-2 device cut out of a preset saved by Bitwig, with its low band set to a low cut and
/// its high band to a high cut. Spliced in after the Sampler for Taygete's cut filter.
const EQ2_DEVICE: &[u8] = include_bytes!("../assets/bitwig_eq2_device.bin");
const EQ2_DEVICE_ID: &str = "01af068e-1e49-4777-a6e6-7f1dc679227a";
const HEADER_LEN: usize = 42;
const META_PADDING: usize = 5000;

// Class ids.
const C_DEVICE_PRESET: u32 = 64;
const C_DECIMAL_ATOM: u32 = 133;
const C_BOOL_ATOM: u32 = 127;
const C_SAMPLE_REFERENCE: u32 = 1193;
const C_FILE_REFERENCE: u32 = 1190;
const C_FILE_LOCATION: u32 = 42;
const C_FILE_CHECKSUM: u32 = 482;
const C_SAMPLE_RESOURCE: u32 = 528;
const C_POLY_VOICES: u32 = 3476;
const C_DRUM_PADS: u32 = 592;
const C_PRESET_DOCUMENT: u32 = 1377;
const C_DRUM_CHOKE: u32 = 1672;

// Field ids.
const F_IDENTIFIER: u32 = 697;
const F_DECIMAL_VALUE: u32 = 310;
const F_BOOL_VALUE: u32 = 303;
const F_PRESET_NAME: u32 = 4830;
const F_DEVICE_NAME: u32 = 154;
const F_CREATOR: u32 = 158;
const F_PAD_CHAINS: u32 = 2272;
const F_FILE_REFERENCES: u32 = 5154;
const F_PAD_DEVICE_CHAIN: u32 = 841;
const F_DEVICE_PRESETS: u32 = 135;
const F_CHOKES: u32 = 6162;
const F_CHOKE_SRC_KEY: u32 = 6164;
const F_CHOKE_DST_KEY: u32 = 6165;
/// Object numbers for things that were not in the template start here, so they can never
/// collide with (or be mistaken for) template objects when references are renumbered.
const NEW_OBJECT_BASE: u32 = 1_000_000;

#[derive(Clone, Debug, PartialEq)]
struct Text {
    wide: bool,
    s: String,
}

impl Text {
    fn new(s: &str) -> Self {
        Self { wide: !s.is_ascii(), s: s.to_string() }
    }
}

#[derive(Clone, Debug)]
enum Node {
    Obj(Obj),
    /// A reference to an object by its number in the *original* file.
    Ref(u32),
}

#[derive(Clone, Debug)]
struct Obj {
    class: u32,
    /// Position of this object in the file it was parsed from (1-based).
    number: u32,
    fields: Vec<(u32, Val)>,
}

#[derive(Clone, Debug)]
enum Val {
    /// Fixed-size payloads that are passed through verbatim (ints, floats, uuids, colours).
    Raw(u8, Vec<u8>),
    Str(Text),
    Obj(Box<Node>),
    Null,
    ObjRef(u32),
    Bytes(Vec<u8>),
    List(Vec<Node>),
    Map(Vec<(Text, Node)>),
    Floats(Vec<u8>),
    Strs(Vec<Text>),
    RouteRef(u32, Text),
    RouteObj(Box<Node>, Text),
}

impl Val {
    /// Integers are stored in the smallest width that holds them.
    fn int(v: i64) -> Val {
        if (-128..=127).contains(&v) {
            Val::Raw(1, vec![v as i8 as u8])
        } else if (-32768..=32767).contains(&v) {
            Val::Raw(2, (v as i16).to_be_bytes().to_vec())
        } else if (i32::MIN as i64..=i32::MAX as i64).contains(&v) {
            Val::Raw(3, (v as i32).to_be_bytes().to_vec())
        } else {
            Val::Raw(4, v.to_be_bytes().to_vec())
        }
    }
    fn double(v: f64) -> Val {
        Val::Raw(7, v.to_be_bytes().to_vec())
    }
    fn bool(v: bool) -> Val {
        Val::Raw(5, vec![v as u8])
    }
    fn text(s: &str) -> Val {
        Val::Str(Text::new(s))
    }
}

type Res<T> = Result<T, String>;

struct Reader<'a> {
    d: &'a [u8],
    p: usize,
    count: u32,
}

impl<'a> Reader<'a> {
    fn raw(&mut self, n: usize) -> Res<&'a [u8]> {
        let s = self.d.get(self.p..self.p + n).ok_or("preset template is truncated")?;
        self.p += n;
        Ok(s)
    }
    fn u32(&mut self) -> Res<u32> {
        Ok(u32::from_be_bytes(self.raw(4)?.try_into().unwrap()))
    }
    fn peek(&self) -> Res<u32> {
        let s = self.d.get(self.p..self.p + 4).ok_or("preset template is truncated")?;
        Ok(u32::from_be_bytes(s.try_into().unwrap()))
    }
    fn u8(&mut self) -> Res<u8> {
        Ok(self.raw(1)?[0])
    }
    fn text(&mut self) -> Res<Text> {
        let n = self.u32()?;
        if n & 0x8000_0000 != 0 {
            let n = (n & 0x7fff_ffff) as usize;
            let b = self.raw(n * 2)?;
            let units: Vec<u16> = b.chunks_exact(2).map(|c| u16::from_be_bytes([c[0], c[1]])).collect();
            Ok(Text { wide: true, s: String::from_utf16_lossy(&units) })
        } else {
            let b = self.raw(n as usize)?;
            Ok(Text { wide: false, s: String::from_utf8_lossy(b).into_owned() })
        }
    }
    fn node(&mut self) -> Res<Node> {
        let class = self.u32()?;
        if class == 1 {
            return Ok(Node::Ref(self.u32()?));
        }
        self.count += 1;
        let number = self.count;
        let mut fields = Vec::new();
        loop {
            let f = self.u32()?;
            if f == 0 {
                break;
            }
            fields.push((f, self.val()?));
        }
        Ok(Node::Obj(Obj { class, number, fields }))
    }
    fn val(&mut self) -> Res<Val> {
        let t = self.u8()?;
        Ok(match t {
            1 | 5 => Val::Raw(t, self.raw(1)?.to_vec()),
            2 => Val::Raw(t, self.raw(2)?.to_vec()),
            3 | 6 => Val::Raw(t, self.raw(4)?.to_vec()),
            4 | 7 => Val::Raw(t, self.raw(8)?.to_vec()),
            0x15 | 0x16 => Val::Raw(t, self.raw(16)?.to_vec()),
            8 => Val::Str(self.text()?),
            9 => Val::Obj(Box::new(self.node()?)),
            0x0a => Val::Null,
            0x0b => Val::ObjRef(self.u32()?),
            0x0d => {
                let n = self.u32()? as usize;
                Val::Bytes(self.raw(n)?.to_vec())
            }
            0x12 => {
                let mut items = Vec::new();
                while self.peek()? != 3 {
                    items.push(self.node()?);
                }
                self.u32()?;
                Val::List(items)
            }
            0x14 => {
                let mut items = Vec::new();
                loop {
                    match self.u8()? {
                        0 => break,
                        1 => {
                            let k = self.text()?;
                            items.push((k, self.node()?));
                        }
                        other => return Err(format!("unexpected map entry type {other}")),
                    }
                }
                Val::Map(items)
            }
            0x17 => {
                let n = self.u32()? as usize;
                Val::Floats(self.raw(n * 4)?.to_vec())
            }
            0x19 => {
                let n = self.u32()?;
                let mut v = Vec::new();
                for _ in 0..n {
                    v.push(self.text()?);
                }
                Val::Strs(v)
            }
            0x1a => {
                if self.peek()? == 1 {
                    self.u32()?;
                    let r = self.u32()?;
                    Val::RouteRef(r, self.text()?)
                } else {
                    let n = self.node()?;
                    Val::RouteObj(Box::new(n), self.text()?)
                }
            }
            other => return Err(format!("unknown value type {other} at offset {}", self.p)),
        })
    }
}

fn put_text(out: &mut Vec<u8>, t: &Text) {
    if t.wide {
        let units: Vec<u16> = t.s.encode_utf16().collect();
        out.extend((0x8000_0000u32 | units.len() as u32).to_be_bytes());
        for u in units {
            out.extend(u.to_be_bytes());
        }
    } else {
        out.extend((t.s.len() as u32).to_be_bytes());
        out.extend(t.s.as_bytes());
    }
}

/// Assigns new object numbers in writing order.
fn number_node(n: &Node, map: &mut HashMap<u32, u32>, next: &mut u32) {
    if let Node::Obj(o) = n {
        *next += 1;
        map.insert(o.number, *next);
        for (_, v) in &o.fields {
            match v {
                Val::Obj(n) | Val::RouteObj(n, _) => number_node(n, map, next),
                Val::List(items) => items.iter().for_each(|n| number_node(n, map, next)),
                Val::Map(items) => items.iter().for_each(|(_, n)| number_node(n, map, next)),
                _ => {}
            }
        }
    }
}

fn put_node(out: &mut Vec<u8>, n: &Node, map: &HashMap<u32, u32>) -> Res<()> {
    match n {
        Node::Ref(r) => {
            let new = map.get(r).ok_or("preset refers to an object that was removed")?;
            out.extend(1u32.to_be_bytes());
            out.extend(new.to_be_bytes());
        }
        Node::Obj(o) => {
            out.extend(o.class.to_be_bytes());
            for (f, v) in &o.fields {
                out.extend(f.to_be_bytes());
                put_val(out, v, map)?;
            }
            out.extend(0u32.to_be_bytes());
        }
    }
    Ok(())
}

fn put_val(out: &mut Vec<u8>, v: &Val, map: &HashMap<u32, u32>) -> Res<()> {
    match v {
        Val::Raw(t, b) => {
            out.push(*t);
            out.extend(b);
        }
        Val::Str(s) => {
            out.push(8);
            put_text(out, s);
        }
        Val::Obj(n) => {
            out.push(9);
            put_node(out, n, map)?;
        }
        Val::Null => out.push(0x0a),
        Val::ObjRef(r) => {
            out.push(0x0b);
            out.extend(map.get(r).ok_or("preset refers to an object that was removed")?.to_be_bytes());
        }
        Val::Bytes(b) => {
            out.push(0x0d);
            out.extend((b.len() as u32).to_be_bytes());
            out.extend(b);
        }
        Val::List(items) => {
            out.push(0x12);
            for n in items {
                put_node(out, n, map)?;
            }
            out.extend(3u32.to_be_bytes());
        }
        Val::Map(items) => {
            out.push(0x14);
            for (k, n) in items {
                out.push(1);
                put_text(out, k);
                put_node(out, n, map)?;
            }
            out.push(0);
        }
        Val::Floats(b) => {
            out.push(0x17);
            out.extend(((b.len() / 4) as u32).to_be_bytes());
            out.extend(b);
        }
        Val::Strs(v) => {
            out.push(0x19);
            out.extend((v.len() as u32).to_be_bytes());
            v.iter().for_each(|s| put_text(out, s));
        }
        Val::RouteRef(r, s) => {
            out.push(0x1a);
            out.extend(1u32.to_be_bytes());
            out.extend(map.get(r).ok_or("preset refers to an object that was removed")?.to_be_bytes());
            put_text(out, s);
        }
        Val::RouteObj(n, s) => {
            out.push(0x1a);
            put_node(out, n, map)?;
            put_text(out, s);
        }
    }
    Ok(())
}

impl Obj {
    fn get(&self, field: u32) -> Option<&Val> {
        self.fields.iter().find(|f| f.0 == field).map(|f| &f.1)
    }
    fn set(&mut self, field: u32, v: Val) {
        if let Some(f) = self.fields.iter_mut().find(|f| f.0 == field) {
            f.1 = v;
        }
    }
    fn identifier(&self) -> Option<&str> {
        match self.get(F_IDENTIFIER) {
            Some(Val::Str(t)) => Some(t.s.as_str()),
            _ => None,
        }
    }
    fn text(&self, field: u32) -> Option<&str> {
        match self.get(field) {
            Some(Val::Str(t)) => Some(t.s.as_str()),
            _ => None,
        }
    }
    /// Calls `f` on this object and every object below it.
    fn walk(&mut self, f: &mut dyn FnMut(&mut Obj)) {
        f(self);
        for (_, v) in self.fields.iter_mut() {
            match v {
                Val::Obj(n) | Val::RouteObj(n, _) => {
                    if let Node::Obj(o) = n.as_mut() {
                        o.walk(f)
                    }
                }
                Val::List(items) => items.iter_mut().for_each(|n| {
                    if let Node::Obj(o) = n {
                        o.walk(f)
                    }
                }),
                Val::Map(items) => items.iter_mut().for_each(|(_, n)| {
                    if let Node::Obj(o) = n {
                        o.walk(f)
                    }
                }),
                _ => {}
            }
        }
    }
    /// Sets the value of the decimal parameter with the given identifier, anywhere below.
    fn set_decimal(&mut self, ident: &str, value: f64) {
        self.walk(&mut |o| {
            if o.class == C_DECIMAL_ATOM && o.identifier() == Some(ident) {
                o.set(F_DECIMAL_VALUE, Val::double(value));
            }
        });
    }
    fn set_bool(&mut self, ident: &str, value: bool) {
        self.walk(&mut |o| {
            if o.class == C_BOOL_ATOM && o.identifier() == Some(ident) {
                o.set(F_BOOL_VALUE, Val::bool(value));
            }
        });
    }
}

/// What the generator needs to know about one slot's sample file.
struct SampleFile {
    /// Name inside the preset's `samples/` folder.
    packaged: String,
    file_name: String,
    abs_path: String,
    bytes: Vec<u8>,
    md5: [u8; 16],
    sample_rate: u32,
    channels: u8,
    seconds: f64,
}

/// Bitwig identifies a machine by a name-based (version 3) UUID of `/etc/machine-id`.
fn machine_id() -> String {
    let Ok(bytes) = std::fs::read("/etc/machine-id") else { return String::new() };
    let mut d = md5::compute(&bytes).0;
    d[6] = (d[6] & 0x0f) | 0x30;
    d[8] = (d[8] & 0x3f) | 0x80;
    let h: String = d.iter().map(|b| format!("{b:02x}")).collect();
    format!("{}-{}-{}-{}-{}", &h[0..8], &h[8..12], &h[12..16], &h[16..20], &h[20..32])
}

fn hostname() -> String {
    std::fs::read_to_string("/proc/sys/kernel/hostname")
        .map(|s| s.trim().to_string())
        .ok()
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| "localhost".into())
}

/// Translates one Taygete slot into the settings of a Sampler on a drum pad.
/// Frequencies are stored on a pitch scale: MIDI note numbers, 69 = 440 Hz.
fn hz_to_pitch(hz: f32) -> f64 {
    69.0 + 12.0 * (hz.max(1.0) as f64 / 440.0).log2()
}

/// Adds an EQ-2 after the Sampler that reproduces the slot's cut filter. Returns false if the
/// slot's filter is fully open and nothing was added.
fn add_cut_filter(pad: &mut Obj, slot: &Slot, index: usize) -> Res<bool> {
    let (low_cut, high_cut) = (slot.cut_lo > 0.01, slot.cut_hi < 0.99);
    if !low_cut && !high_cut {
        return Ok(false);
    }
    let mut r = Reader { d: EQ2_DEVICE, p: 0, count: NEW_OBJECT_BASE + 1000 * (index as u32 + 1) };
    let Node::Obj(mut eq) = r.node()? else { return Err("EQ-2 snippet is not a device".into()) };
    eq.set_decimal("LO_FREQ", hz_to_pitch(cut_to_hz(slot.cut_lo)));
    eq.set_decimal("HI_FREQ", hz_to_pitch(cut_to_hz(slot.cut_hi)));
    eq.set_bool("LO_ENABLE", low_cut);
    eq.set_bool("HI_ENABLE", high_cut);
    // The pad's own chain (not the chains nested inside the Sampler).
    let Some((_, Val::Obj(chain))) = pad.fields.iter_mut().find(|f| f.0 == F_PAD_DEVICE_CHAIN) else {
        return Err("drum pad has no device chain".into());
    };
    let Node::Obj(chain) = chain.as_mut() else { return Err("drum pad chain is a reference".into()) };
    let Some((_, Val::List(devices))) = chain.fields.iter_mut().find(|f| f.0 == F_DEVICE_PRESETS) else {
        return Err("drum pad chain has no device list".into());
    };
    devices.push(Node::Obj(eq));
    Ok(true)
}

fn patch_pad(pad: &mut Obj, slot: &Slot, project: &Project, any_solo: bool, file: &SampleFile, display_name: &str) {
    let user = std::env::var("USER").unwrap_or_default();
    let host = hostname();
    let machine = machine_id();
    let (a, b) = (slot.start.min(slot.end) as f64, slot.start.max(slot.end) as f64);
    let (start, end) = (a * file.seconds, (b * file.seconds).max(a * file.seconds + 0.001));
    let reverse = slot.reverse;
    let poly = slot.poly;

    pad.walk(&mut |o| match o.class {
        C_DEVICE_PRESET if o.text(F_DEVICE_NAME) == Some("Sampler") => {
            o.set(F_PRESET_NAME, Val::text(display_name));
        }
        C_SAMPLE_REFERENCE => {
            o.set(4767, Val::text(&file.file_name));
            o.set(148, Val::int(file.sample_rate as i64));
            o.set(149, Val::double(file.seconds));
            o.set(150, Val::int(file.channels as i64));
        }
        C_FILE_REFERENCE => {
            o.set(1298, Val::text(&file.file_name));
            o.set(3386, Val::text(&format!("samples/{}", file.packaged)));
            o.set(23, Val::int(file.bytes.len() as i64));
        }
        C_FILE_LOCATION => {
            o.set(56, Val::text(&host));
            o.set(1229, Val::text(&machine));
            o.set(58, Val::text(&user));
            o.set(59, Val::text(&file.abs_path));
        }
        C_FILE_CHECKSUM => o.set(22, Val::Bytes(file.md5.to_vec())),
        C_SAMPLE_RESOURCE => {
            o.set(1886, Val::double(start));
            o.set(1887, Val::double(end));
            o.set(1888, Val::double(start));
            o.set(1889, Val::double(end));
            o.set(1892, Val::bool(reverse));
        }
        C_POLY_VOICES if !poly => o.set(10495, Val::int(1)),
        _ => {}
    });

    // Pitch (the kit pitch applies to every slot).
    pad.set_decimal("TRANSPOSE", (slot.pitch + project.kit_pitch) as f64);

    // Amp envelope. Times are stored as log10(seconds).
    let region = (end - start).max(0.01);
    let log = |secs: f64| secs.max(0.001).log10();
    pad.set_decimal("AMP_ATTACK_TIME", -3.0);
    pad.set_decimal("AMP_HOLD_TIME", log(hold_seconds(slot.hold) as f64));
    match decay_seconds(slot.decay) {
        Some(d) => {
            // Taygete's decay runs to silence, so the sustain level is zero.
            pad.set_decimal("AMP_DECAY_TIME", log(d as f64));
            pad.set_decimal("AMP_SUSTAIN_LEVEL", 0.0);
            pad.set_decimal("AMP_RELEASE_TIME", log(d as f64));
        }
        None => {
            // Drums should ring out however short the note is: a long release does that.
            pad.set_decimal("AMP_SUSTAIN_LEVEL", 1.0);
            pad.set_decimal("AMP_RELEASE_TIME", log((region * 4.0).clamp(1.0, 30.0)));
        }
    }

    // Velocity sensitivity as a level range in dB.
    let floor = (1.0 - slot.vel_volume as f64).max(0.001);
    pad.set_decimal("VELOCITY_SENSITIVETY", (-20.0 * floor.log10()).clamp(0.0, 60.0));

    // Pad mixer.
    let audible = !slot.mute && (!any_solo || slot.solo);
    let gain = (slot.volume * slot.volume * project.kit_level) as f64;
    pad.set_decimal("VOLUME", gain.clamp(0.0, 2.0));
    pad.set_decimal("PANORAMA", slot.pan.clamp(-1.0, 1.0) as f64);
    pad.set_bool("MUTE", !audible);
}

fn crc32(data: &[u8]) -> u32 {
    let mut table = [0u32; 256];
    for (i, t) in table.iter_mut().enumerate() {
        let mut c = i as u32;
        for _ in 0..8 {
            c = if c & 1 != 0 { 0xEDB8_8320 ^ (c >> 1) } else { c >> 1 };
        }
        *t = c;
    }
    let mut crc = 0xFFFF_FFFFu32;
    for &b in data {
        crc = table[((crc ^ b as u32) & 0xFF) as usize] ^ (crc >> 8);
    }
    !crc
}

/// A minimal zip archive with stored (uncompressed) entries.
fn zip_stored(files: &[(String, &[u8])]) -> Vec<u8> {
    let mut out = Vec::new();
    let mut central = Vec::new();
    for (name, data) in files {
        let offset = out.len() as u32;
        let crc = crc32(data);
        let size = data.len() as u32;
        let head = |sig: u32, out: &mut Vec<u8>, central_extra: bool| {
            out.extend(sig.to_le_bytes());
            if central_extra {
                out.extend(20u16.to_le_bytes()); // version made by
            }
            out.extend(20u16.to_le_bytes()); // version needed
            out.extend(0x0800u16.to_le_bytes()); // UTF-8 names
            out.extend(0u16.to_le_bytes()); // stored
            out.extend(0u16.to_le_bytes()); // time
            out.extend(0x0021u16.to_le_bytes()); // date: 1980-01-01
            out.extend(crc.to_le_bytes());
            out.extend(size.to_le_bytes());
            out.extend(size.to_le_bytes());
            out.extend((name.len() as u16).to_le_bytes());
            out.extend(0u16.to_le_bytes()); // extra length
        };
        head(0x0403_4b50, &mut out, false);
        out.extend(name.as_bytes());
        out.extend(*data);
        head(0x0201_4b50, &mut central, true);
        central.extend(0u16.to_le_bytes()); // comment length
        central.extend(0u16.to_le_bytes()); // disk number
        central.extend(0u16.to_le_bytes()); // internal attributes
        central.extend(0u32.to_le_bytes()); // external attributes
        central.extend(offset.to_le_bytes());
        central.extend(name.as_bytes());
    }
    let cd_offset = out.len() as u32;
    let cd_len = central.len() as u32;
    out.extend(central);
    out.extend(0x0605_4b50u32.to_le_bytes());
    out.extend(0u16.to_le_bytes());
    out.extend(0u16.to_le_bytes());
    out.extend((files.len() as u16).to_le_bytes());
    out.extend((files.len() as u16).to_le_bytes());
    out.extend(cd_len.to_le_bytes());
    out.extend(cd_offset.to_le_bytes());
    out.extend(0u16.to_le_bytes());
    out
}

/// Builds the preset file for a project. `decode` supplies decoded audio for a path (used
/// for sample rate, length and channel count).
pub fn kit_preset(project: &Project, decode: &dyn Fn(&str) -> Option<std::sync::Arc<SampleData>>) -> Res<Vec<u8>> {
    // --- Parse the template ---
    let mut r = Reader { d: TEMPLATE, p: HEADER_LEN, count: 0 };
    if TEMPLATE.get(..4) != Some(b"BtWg".as_slice()) || r.u32()? != 4 {
        return Err("preset template is not a Bitwig file".into());
    }
    let meta_name = r.text()?;
    let mut meta: Vec<(Text, Val)> = Vec::new();
    while r.peek()? != 0 {
        if r.u32()? != 1 {
            return Err("unexpected entry in preset metadata".into());
        }
        let k = r.text()?;
        meta.push((k, r.val()?));
    }
    r.u32()?;
    while r.u8()? != 0x0a {}
    r.count = 0;
    let Node::Obj(mut root) = r.node()? else { return Err("preset template has no body".into()) };
    if root.class != C_PRESET_DOCUMENT {
        return Err("preset template is not a preset document".into());
    }

    // --- Gather the sample files ---
    let mut files: Vec<Option<SampleFile>> = Vec::new();
    let mut used: HashMap<String, String> = HashMap::new(); // packaged name -> absolute path
    for slot in project.slots.iter() {
        let Some(s) = &slot.sample else {
            files.push(None);
            continue;
        };
        let path = Path::new(&s.path);
        let (Ok(bytes), Some(data)) = (std::fs::read(path), decode(&s.path)) else {
            files.push(None);
            continue;
        };
        let file_name = path.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_else(|| "sample.wav".into());
        // Two different files with the same name must not collide inside the preset.
        let mut packaged = file_name.clone();
        let mut n = 2;
        while used.get(&packaged).map(|p| p != &s.path).unwrap_or(false) {
            let (stem, ext) = file_name.rsplit_once('.').unwrap_or((&file_name, "wav"));
            packaged = format!("{stem} {n}.{ext}");
            n += 1;
        }
        used.insert(packaged.clone(), s.path.clone());
        files.push(Some(SampleFile {
            packaged,
            file_name,
            abs_path: s.path.clone(),
            md5: md5::compute(&bytes).0,
            bytes,
            sample_rate: data.sample_rate.round() as u32,
            channels: data.channels.max(1),
            seconds: data.frames() as f64 / data.sample_rate.max(1.0) as f64,
        }));
    }
    if files.iter().all(|f| f.is_none()) {
        return Err("The kit is empty — load some samples first.".into());
    }

    // --- Patch the tree ---
    let any_solo = project.slots.iter().any(|s| s.solo);
    let name = if project.name.trim().is_empty() { "Taygete Kit" } else { project.name.trim() };
    let mut patched = 0;
    let mut uses_eq = false;
    let mut error: Option<String> = None;
    root.walk(&mut |o| {
        if o.class == C_DEVICE_PRESET && o.text(F_DEVICE_NAME) == Some("Drum Machine") {
            o.set(F_PRESET_NAME, Val::text(name));
            o.set(F_CREATOR, Val::text("Taygete"));
        }
        if o.class == C_DRUM_PADS {
            let Some((_, Val::List(pads))) = o.fields.iter_mut().find(|f| f.0 == F_PAD_CHAINS) else { return };
            let mut kept = Vec::new();
            for (i, pad) in pads.drain(..).enumerate() {
                let Node::Obj(mut pad) = pad else { continue };
                let Some(Some(file)) = files.get(i) else { continue };
                let slot = &project.slots[i];
                let display = slot.sample.as_ref().map(|s| s.name.as_str()).unwrap_or("Sample");
                patch_pad(&mut pad, slot, project, any_solo, file, display);
                match add_cut_filter(&mut pad, slot, i) {
                    Ok(added) => uses_eq |= added,
                    Err(e) => error = Some(e),
                }
                patched += 1;
                kept.push(Node::Obj(pad));
            }
            *pads = kept;

            // Mute groups: every member of a group chokes every other member.
            let mut chokes = Vec::new();
            for a in 0..NUM_SLOTS {
                for b in 0..NUM_SLOTS {
                    let (ga, gb) = (project.slots[a].mute_group, project.slots[b].mute_group);
                    let present = |i: usize| matches!(files.get(i), Some(Some(_)));
                    if a != b && ga > 0 && ga == gb && present(a) && present(b) {
                        chokes.push(Node::Obj(Obj {
                            class: C_DRUM_CHOKE,
                            number: NEW_OBJECT_BASE + chokes.len() as u32 + 1,
                            fields: vec![
                                (F_CHOKE_SRC_KEY, Val::int((MIDI_BASE_NOTE as usize + a) as i64)),
                                (F_CHOKE_DST_KEY, Val::int((MIDI_BASE_NOTE as usize + b) as i64)),
                            ],
                        }));
                    }
                }
            }
            o.set(F_CHOKES, Val::List(chokes));
        }
    });
    if let Some(e) = error {
        return Err(e);
    }
    if patched == 0 {
        return Err("preset template has no drum pads".into());
    }

    // --- Renumber objects and drop references to the pads that were removed ---
    let mut map = HashMap::new();
    let mut next = 0u32;
    number_node(&Node::Obj(root.clone()), &mut map, &mut next);
    if let Some((_, Val::List(refs))) = root.fields.iter_mut().find(|f| f.0 == F_FILE_REFERENCES) {
        refs.retain(|n| matches!(n, Node::Ref(r) if map.contains_key(r)));
    }

    // --- Metadata ---
    for (k, v) in meta.iter_mut() {
        match k.s.as_str() {
            "creator" => *v = Val::text("Taygete"),
            "comment" => *v = Val::text("Kit exported from Taygete"),
            "referenced_device_ids" if uses_eq => {
                if let Val::Strs(ids) = v {
                    if !ids.iter().any(|t| t.s == EQ2_DEVICE_ID) {
                        // Bitwig lists the container (the Drum Machine) last.
                        let at = ids.len().saturating_sub(1);
                        ids.insert(at, Text::new(EQ2_DEVICE_ID));
                    }
                }
            }
            _ => {}
        }
    }

    // --- Serialise ---
    let mut meta_bytes = Vec::new();
    meta_bytes.extend(4u32.to_be_bytes());
    put_text(&mut meta_bytes, &meta_name);
    for (k, v) in &meta {
        meta_bytes.extend(1u32.to_be_bytes());
        put_text(&mut meta_bytes, k);
        put_val(&mut meta_bytes, v, &map)?;
    }
    meta_bytes.extend(0u32.to_be_bytes());
    let mut body = Vec::new();
    put_node(&mut body, &Node::Obj(root), &map)?;

    let body_start = HEADER_LEN + meta_bytes.len() + META_PADDING + 1;
    let zip_start = body_start + body.len();
    let mut entries: Vec<(String, &[u8])> = Vec::new();
    for f in files.iter().flatten() {
        let name = format!("samples/{}", f.packaged);
        if !entries.iter().any(|e| e.0 == name) {
            entries.push((name, &f.bytes));
        }
    }
    let mut out = Vec::with_capacity(zip_start + entries.iter().map(|e| e.1.len() + 200).sum::<usize>());
    // The first 16 header characters (magic, version, type) are taken from the template.
    out.extend(&TEMPLATE[..16]);
    out.extend(format!("{:08x}{:08x}{:08x}00", body_start, 0, zip_start).as_bytes());
    out.extend(&meta_bytes);
    out.extend(std::iter::repeat(b' ').take(META_PADDING));
    out.push(b'\n');
    out.extend(&body);
    out.extend(zip_stored(&entries));
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Parsing the template and writing it back unchanged must reproduce it exactly.
    #[test]
    fn template_round_trips() {
        let mut r = Reader { d: TEMPLATE, p: HEADER_LEN, count: 0 };
        assert_eq!(r.u32().unwrap(), 4);
        let name = r.text().unwrap();
        let mut meta = Vec::new();
        while r.peek().unwrap() != 0 {
            assert_eq!(r.u32().unwrap(), 1);
            let k = r.text().unwrap();
            meta.push((k, r.val().unwrap()));
        }
        r.u32().unwrap();
        let meta_end = r.p;
        while r.u8().unwrap() != 0x0a {}
        let body_start = r.p;
        r.count = 0;
        let root = r.node().unwrap();
        assert_eq!(r.p, TEMPLATE.len());

        let mut map = HashMap::new();
        let mut next = 0;
        number_node(&root, &mut map, &mut next);
        assert!(map.iter().all(|(a, b)| a == b));
        let mut out = Vec::new();
        out.extend(4u32.to_be_bytes());
        put_text(&mut out, &name);
        for (k, v) in &meta {
            out.extend(1u32.to_be_bytes());
            put_text(&mut out, k);
            put_val(&mut out, v, &map).unwrap();
        }
        out.extend(0u32.to_be_bytes());
        assert_eq!(out, &TEMPLATE[HEADER_LEN..meta_end]);
        let mut body = Vec::new();
        put_node(&mut body, &root, &map).unwrap();
        assert_eq!(body, &TEMPLATE[body_start..]);
    }

    #[test]
    fn crc_matches_reference() {
        assert_eq!(crc32(b"123456789"), 0xCBF4_3926);
    }
}
