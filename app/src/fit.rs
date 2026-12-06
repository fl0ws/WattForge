//! A minimal FIT activity writer (Garmin's binary format, which Strava and Garmin Connect take).
//!
//! Writes: file_id, timer start/stop events (pauses), one record per second while riding, one
//! lap, one session (cycling / indoor cycling) and the activity message.

/// FIT time starts at 1989-12-31 00:00:00 UTC.
const FIT_EPOCH: i64 = 631_065_600;

/// One second of the ride.
#[derive(Clone, Debug, PartialEq)]
pub struct Rec {
    pub unix: i64,
    pub power: Option<u16>,
    pub cadence: Option<u8>,
    pub hr: Option<u8>,
    pub paused: bool,
}

// Base types
const ENUM: u8 = 0x00;
const U8: u8 = 0x02;
const U16: u8 = 0x84;
const U32: u8 = 0x86;
const U32Z: u8 = 0x8C;

#[derive(Clone, Copy)]
enum V {
    E(u8),
    B(Option<u8>),
    W(Option<u16>),
    D(Option<u32>),
    Z(u32),
}

impl V {
    fn ty(self) -> (u8, u8) {
        match self {
            V::E(_) => (1, ENUM),
            V::B(_) => (1, U8),
            V::W(_) => (2, U16),
            V::D(_) => (4, U32),
            V::Z(_) => (4, U32Z),
        }
    }
    fn put(self, out: &mut Vec<u8>) {
        match self {
            V::E(v) => out.push(v),
            V::B(v) => out.push(v.unwrap_or(0xFF)),
            V::W(v) => out.extend(v.unwrap_or(0xFFFF).to_le_bytes()),
            V::D(v) => out.extend(v.unwrap_or(0xFFFF_FFFF).to_le_bytes()),
            V::Z(v) => out.extend(v.to_le_bytes()),
        }
    }
}

struct Writer {
    data: Vec<u8>,
    defined: [bool; 16],
}

impl Writer {
    /// Message `global` as local type `local`; the field layout must stay the same per local type.
    fn msg(&mut self, local: u8, global: u16, fields: &[(u8, V)]) {
        if !self.defined[local as usize] {
            self.defined[local as usize] = true;
            self.data.push(0x40 | local);
            self.data.extend([0, 0]); // reserved, little endian
            self.data.extend(global.to_le_bytes());
            self.data.push(fields.len() as u8);
            for (num, v) in fields {
                let (size, base) = v.ty();
                self.data.extend([*num, size, base]);
            }
        }
        self.data.push(local);
        for (_, v) in fields {
            v.put(&mut self.data);
        }
    }
}

fn crc(mut crc: u16, bytes: &[u8]) -> u16 {
    const T: [u16; 16] = [
        0x0000, 0xCC01, 0xD801, 0x1400, 0xF001, 0x3C00, 0x2800, 0xE401, 0xA001, 0x6C00, 0x7800, 0xB401, 0x5000, 0x9C01,
        0x8801, 0x4400,
    ];
    for &b in bytes {
        let t = T[(crc & 0xF) as usize];
        crc = ((crc >> 4) & 0x0FFF) ^ t ^ T[(b & 0xF) as usize];
        let t = T[(crc & 0xF) as usize];
        crc = ((crc >> 4) & 0x0FFF) ^ t ^ T[(b >> 4) as usize];
    }
    crc
}

fn ts(unix: i64) -> V {
    V::D(Some((unix - FIT_EPOCH).max(0) as u32))
}

/// Summary numbers, also used for the ride list.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Totals {
    pub elapsed_s: u32,
    pub moving_s: u32,
    pub avg_power: Option<u16>,
    pub max_power: Option<u16>,
    pub avg_hr: Option<u8>,
    pub max_hr: Option<u8>,
    pub avg_cadence: Option<u8>,
    pub kj: f64,
}

pub fn totals(recs: &[Rec]) -> Totals {
    let moving: Vec<&Rec> = recs.iter().filter(|r| !r.paused).collect();
    let avg = |v: Vec<f64>| (!v.is_empty()).then(|| v.iter().sum::<f64>() / v.len() as f64);
    let power: Vec<f64> = moving.iter().filter_map(|r| r.power.map(f64::from)).collect();
    let hr: Vec<f64> = moving.iter().filter_map(|r| r.hr.map(f64::from)).collect();
    let cad: Vec<f64> = moving.iter().filter_map(|r| r.cadence.map(f64::from)).filter(|&c| c > 0.0).collect();
    Totals {
        elapsed_s: match (recs.first(), recs.last()) {
            (Some(a), Some(b)) => (b.unix - a.unix + 1) as u32,
            _ => 0,
        },
        moving_s: moving.len() as u32,
        avg_power: avg(power.clone()).map(|v| v.round() as u16),
        max_power: power.iter().cloned().fold(None, |m: Option<f64>, v| Some(m.map_or(v, |m| m.max(v)))).map(|v| v as u16),
        avg_hr: avg(hr.clone()).map(|v| v.round() as u8),
        max_hr: hr.iter().cloned().fold(None, |m: Option<f64>, v| Some(m.map_or(v, |m| m.max(v)))).map(|v| v as u8),
        avg_cadence: avg(cad).map(|v| v.round() as u8),
        kj: power.iter().sum::<f64>() / 1000.0,
    }
}

/// The whole .fit file for a ride. `recs` are one per second, in order.
pub fn activity(recs: &[Rec]) -> Vec<u8> {
    let mut w = Writer { data: Vec::new(), defined: [false; 16] };
    let start = recs.first().map_or(FIT_EPOCH, |r| r.unix);
    let end = recs.last().map_or(start, |r| r.unix);
    let t = totals(recs);

    // file_id: activity, made by a "development" manufacturer.
    w.msg(0, 0, &[(0, V::E(4)), (1, V::W(Some(255))), (2, V::W(Some(1))), (3, V::Z(0x5746_0001)), (4, ts(start))]);

    // event: timer start / stop_all
    let event = |w: &mut Writer, unix: i64, ty: u8| w.msg(1, 21, &[(253, ts(unix)), (0, V::E(0)), (1, V::E(ty))]);
    let mut paused = true;
    for r in recs {
        if r.paused != paused {
            event(&mut w, r.unix, if r.paused { 4 } else { 0 });
            paused = r.paused;
        }
        if !r.paused {
            w.msg(2, 20, &[(253, ts(r.unix)), (7, V::W(r.power)), (4, V::B(r.cadence)), (3, V::B(r.hr))]);
        }
    }
    if !paused {
        event(&mut w, end, 4);
    }

    let ms = |s: u32| V::D(Some(s * 1000));
    // lap (one for the whole ride)
    w.msg(
        3,
        19,
        &[
            (253, ts(end)),
            (0, V::E(9)),
            (1, V::E(1)),
            (2, ts(start)),
            (7, ms(t.elapsed_s)),
            (8, ms(t.moving_s)),
            (15, V::B(t.avg_hr)),
            (16, V::B(t.max_hr)),
            (17, V::B(t.avg_cadence)),
            (19, V::W(t.avg_power)),
            (20, V::W(t.max_power)),
        ],
    );
    // session: cycling / indoor cycling
    w.msg(
        4,
        18,
        &[
            (253, ts(end)),
            (0, V::E(8)),
            (1, V::E(1)),
            (2, ts(start)),
            (5, V::E(2)),
            (6, V::E(6)),
            (7, ms(t.elapsed_s)),
            (8, ms(t.moving_s)),
            (16, V::B(t.avg_hr)),
            (17, V::B(t.max_hr)),
            (18, V::B(t.avg_cadence)),
            (20, V::W(t.avg_power)),
            (21, V::W(t.max_power)),
            (25, V::W(Some(0))),
            (26, V::W(Some(1))),
        ],
    );
    // activity
    w.msg(5, 34, &[(253, ts(end)), (0, ms(t.moving_s)), (1, V::W(Some(1))), (2, V::E(0)), (3, V::E(26)), (4, V::E(1))]);

    let mut out = Vec::with_capacity(w.data.len() + 16);
    out.push(14);
    out.push(0x20); // protocol 2.0
    out.extend(2132u16.to_le_bytes()); // profile 21.32
    out.extend((w.data.len() as u32).to_le_bytes());
    out.extend(b".FIT");
    let hc = crc(0, &out);
    out.extend(hc.to_le_bytes());
    out.extend(&w.data);
    let fc = crc(0, &out);
    out.extend(fc.to_le_bytes());
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use fitparser::profile::MesgNum;
    use fitparser::Value;

    fn ride() -> Vec<Rec> {
        let t0 = 1_780_000_000;
        (0..600)
            .map(|i| Rec {
                unix: t0 + i,
                power: Some(180 + (i % 40) as u16),
                cadence: Some(88),
                hr: if (200..260).contains(&i) { None } else { Some(140) },
                paused: (300..360).contains(&i),
            })
            .collect()
    }

    #[test]
    fn totals_skip_pauses() {
        let t = totals(&ride());
        assert_eq!(t.elapsed_s, 600);
        assert_eq!(t.moving_s, 540);
        assert_eq!(t.max_power, Some(219));
        assert_eq!(t.avg_hr, Some(140));
        assert!((t.kj - 540.0 * 0.1995).abs() < 1.0, "{}", t.kj);
    }

    #[test]
    fn writes_a_valid_fit_file() {
        let bytes = activity(&ride());
        let msgs = fitparser::from_bytes(&bytes).expect("parses, CRCs check out");
        let count = |k: MesgNum| msgs.iter().filter(|m| m.kind() == k).count();
        assert_eq!(count(MesgNum::Record), 540);
        assert_eq!(count(MesgNum::Session), 1);
        assert_eq!(count(MesgNum::Lap), 1);
        assert_eq!(count(MesgNum::Activity), 1);
        assert_eq!(count(MesgNum::Event), 4, "start, pause, resume, stop");

        let session = msgs.iter().find(|m| m.kind() == MesgNum::Session).unwrap();
        let field = |name: &str| session.fields().iter().find(|f| f.name() == name).map(|f| f.value().clone());
        assert_eq!(field("sport"), Some(Value::String("cycling".into())));
        assert_eq!(field("sub_sport"), Some(Value::String("indoor_cycling".into())));
        let rec = msgs.iter().find(|m| m.kind() == MesgNum::Record).unwrap();
        assert!(rec.fields().iter().any(|f| f.name() == "power" && f.value() == &Value::UInt16(180)));
        let gap = msgs.iter().filter(|m| m.kind() == MesgNum::Record).nth(210).unwrap();
        assert!(!gap.fields().iter().any(|f| f.name() == "heart_rate"), "missing HR is left out, not 255");
    }
}
