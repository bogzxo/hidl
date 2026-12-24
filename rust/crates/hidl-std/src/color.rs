//! Deterministic pure-Rust color operations (F4) using `libm` soft-floats.
//!
//! Colors are represented as `Value::Vec4([r, g, b, a])` in linear-clamped sRGB
//! `[0.0, 1.0]`, keeping values immutable and snapshot-safe without heap GC pressure.

use super::*;
use std::rc::Rc;

const DEG_TO_RAD: f64 = core::f64::consts::PI / 180.0;
const RAD_TO_DEG: f64 = 180.0 / core::f64::consts::PI;

fn float_arg(a: &[V], i: usize) -> Result<f64> {
    match a[i] {
        V::F64(x) if x.is_finite() => Ok(x),
        V::F32(x) if x.is_finite() => Ok(x as f64),
        V::Int(x) => Ok(x as f64),
        V::Percent(x) if x.is_finite() => Ok(x / 100.0),
        _ => Err(Error::Argument(i)),
    }
}

fn angle_arg(a: &[V], i: usize) -> Result<f64> {
    match a[i] {
        V::Degrees(x) if x.is_finite() => Ok(x),
        _ => Err(Error::Argument(i)),
    }
}

fn vec4_arg(a: &[V], i: usize) -> Result<[f32; 4]> {
    match &a[i] {
        V::Vec4(v) => Ok(**v),
        _ => Err(Error::Argument(i)),
    }
}

fn clamp01(x: f64) -> f64 {
    if x < 0.0 {
        0.0
    } else if x > 1.0 {
        1.0
    } else {
        x
    }
}

fn srgb_to_linear(c: f64) -> f64 {
    if c <= 0.04045 {
        c / 12.92
    } else {
        libm::pow((c + 0.055) / 1.055, 2.4)
    }
}

fn linear_to_srgb(c: f64) -> f64 {
    let c = clamp01(c);
    if c <= 0.003_130_8 {
        12.92 * c
    } else {
        1.055 * libm::pow(c, 1.0 / 2.4) - 0.055
    }
}

/// Convert OKLCH `(l, c, h_deg)` into sRGB `[r, g, b]`.
pub fn oklch_to_srgb(l: f64, c: f64, h_deg: f64) -> [f32; 3] {
    let h_rad = h_deg * DEG_TO_RAD;
    let a = c * libm::cos(h_rad);
    let b = c * libm::sin(h_rad);

    let l_ = l + 0.396_337_777_4 * a + 0.215_803_757_3 * b;
    let m_ = l - 0.105_561_345_8 * a - 0.063_854_172_8 * b;
    let s_ = l - 0.089_484_177_5 * a - 1.291_485_548_0 * b;

    let l3 = l_ * l_ * l_;
    let m3 = m_ * m_ * m_;
    let s3 = s_ * s_ * s_;

    let r = 4.076_741_662_1 * l3 - 3.307_711_591_3 * m3 + 0.230_969_929_2 * s3;
    let g = -1.268_438_004_6 * l3 + 2.609_757_401_1 * m3 - 0.341_319_396_5 * s3;
    let bl = -0.004_196_086_3 * l3 - 0.703_418_614_7 * m3 + 1.707_614_701_0 * s3;

    [
        linear_to_srgb(r) as f32,
        linear_to_srgb(g) as f32,
        linear_to_srgb(bl) as f32,
    ]
}

/// Convert sRGB `[r, g, b]` into OKLCH `(l, c, h_deg)`.
pub fn srgb_to_oklch(r: f32, g: f32, b: f32) -> (f64, f64, f64) {
    let lr = srgb_to_linear(clamp01(r as f64));
    let lg = srgb_to_linear(clamp01(g as f64));
    let lb = srgb_to_linear(clamp01(b as f64));

    let l = libm::cbrt(0.412_221_470_8 * lr + 0.536_332_536_3 * lg + 0.051_445_992_9 * lb);
    let m = libm::cbrt(0.211_903_498_2 * lr + 0.680_699_545_1 * lg + 0.107_396_956_6 * lb);
    let s = libm::cbrt(0.088_302_461_9 * lr + 0.281_718_837_6 * lg + 0.629_978_700_5 * lb);

    let ok_l = 0.210_454_255_3 * l + 0.793_617_785_0 * m - 0.004_072_046_8 * s;
    let ok_a = 1.977_998_495_1 * l - 2.428_592_205_0 * m + 0.450_593_709_9 * s;
    let ok_b = 0.025_904_037_1 * l + 0.782_771_766_2 * m - 0.808_675_766_0 * s;

    let c = libm::hypot(ok_a, ok_b);
    let mut h = libm::atan2(ok_b, ok_a) * RAD_TO_DEG;
    if h < 0.0 {
        h += 360.0;
    }
    (ok_l, c, h)
}

fn from_hex_int(hex: i64) -> [f32; 4] {
    let raw = hex as u64;
    if raw > 0x00ff_ffff {
        let r = ((raw >> 24) & 0xff) as f32 / 255.0;
        let g = ((raw >> 16) & 0xff) as f32 / 255.0;
        let b = ((raw >> 8) & 0xff) as f32 / 255.0;
        let a = (raw & 0xff) as f32 / 255.0;
        [r, g, b, a]
    } else {
        let r = ((raw >> 16) & 0xff) as f32 / 255.0;
        let g = ((raw >> 8) & 0xff) as f32 / 255.0;
        let b = (raw & 0xff) as f32 / 255.0;
        [r, g, b, 1.0]
    }
}

fn adjust_lightness(rgba: [f32; 4], delta: f64) -> [f32; 4] {
    let (l, c, h) = srgb_to_oklch(rgba[0], rgba[1], rgba[2]);
    let [r, g, b] = oklch_to_srgb(clamp01(l + delta), c, h);
    [r, g, b, rgba[3]]
}

pub(super) const FUNCTIONS: &[Export] = exports! {
    "color.from_hex"(hex:"int")->"vec4"=>|_,a|{
        let rgba = from_hex_int(int(a,0)?);
        Ok(V::Vec4(Rc::new(rgba)))
    },
    "color.oklch"(l:"float",c:"float",h:"angle")->"vec4"=>|_,a|{
        let l = clamp01(float_arg(a,0)?);
        let c = float_arg(a,1)?.max(0.0);
        let h = angle_arg(a,2)?;
        let [r,g,b] = oklch_to_srgb(l,c,h);
        Ok(V::Vec4(Rc::new([r,g,b,1.0])))
    },
    "color.to_oklch"(color:"vec4")->"vec4"=>|_,a|{
        let rgba = vec4_arg(a,0)?;
        let (l,c,h) = srgb_to_oklch(rgba[0],rgba[1],rgba[2]);
        Ok(V::Vec4(Rc::new([l as f32, c as f32, h as f32, rgba[3]])))
    },
    "color.lighter"(color:"vec4",amount:"float")->"vec4"=>|_,a|{
        let rgba = vec4_arg(a,0)?;
        let amt = float_arg(a,1)?;
        Ok(V::Vec4(Rc::new(adjust_lightness(rgba, amt))))
    },
    "color.darker"(color:"vec4",amount:"float")->"vec4"=>|_,a|{
        let rgba = vec4_arg(a,0)?;
        let amt = float_arg(a,1)?;
        Ok(V::Vec4(Rc::new(adjust_lightness(rgba, -amt))))
    },
    "color.gradient"(from:"vec4",to:"vec4",steps:"int")->"list"=>|h,a|{
        let start = vec4_arg(a,0)?;
        let end = vec4_arg(a,1)?;
        let n = int(a,2)?;
        if !(2..=1_048_576).contains(&n) {
            return Err(Error::Data("gradient steps must be between 2 and 1048576"));
        }
        let (l0, c0, h0) = srgb_to_oklch(start[0], start[1], start[2]);
        let (l1, c1, h1) = srgb_to_oklch(end[0], end[1], end[2]);
        let mut dh = h1 - h0;
        if dh > 180.0 { dh -= 360.0; }
        if dh < -180.0 { dh += 360.0; }
        let mut out = Vec::with_capacity(n as usize);
        for i in 0..n {
            let t = i as f64 / (n - 1) as f64;
            let [r, g, b] = oklch_to_srgb(
                l0 + (l1 - l0) * t,
                c0 + (c1 - c0) * t,
                h0 + dh * t,
            );
            let alpha = (start[3] as f64 + (end[3] as f64 - start[3] as f64) * t) as f32;
            out.push(V::Vec4(Rc::new([r, g, b, alpha])));
        }
        Ok(V::List(h.list_from(out)?))
    },
};
