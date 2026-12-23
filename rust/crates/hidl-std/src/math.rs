//! All transcendental operations use a pinned software implementation.
//! Round at the requested width, including intermediate results.
use super::*;

fn f64_value(n: f64) -> V {
    V::F64(hidl_runtime::canonical_f64(n))
}
fn f32_value(n: f32) -> V {
    V::F32(hidl_runtime::canonical_f32(n))
}

macro_rules! unary {
    ($wide:ident,$narrow:ident) => {
        |_, a| match a[0] {
            V::F64(x) => Ok(f64_value(libm::$wide(x))),
            V::F32(x) => Ok(f32_value(libm::$narrow(x))),
            _ => Err(Error::Argument(0)),
        }
    };
}
macro_rules! unary_hw {
    ($method:ident) => {
        |_, a| match a[0] {
            V::F64(x) => Ok(f64_value(x.$method())),
            V::F32(x) => Ok(f32_value(x.$method())),
            _ => Err(Error::Argument(0)),
        }
    };
}
macro_rules! binary {
    ($wide:ident,$narrow:ident) => {
        |_, a| match (&a[0], &a[1]) {
            (V::F64(x), V::F64(y)) => Ok(f64_value(libm::$wide(*x, *y))),
            (V::F32(x), V::F32(y)) => Ok(f32_value(libm::$narrow(*x, *y))),
            (V::F32(_) | V::F64(_), _) => Err(Error::Argument(1)),
            _ => Err(Error::Argument(0)),
        }
    };
}

/// SplitMix64 at a zero-based stream index. Both inputs are explicit script
/// state. Acquiring a seed from outside the VM is a separate host effect.
pub fn sample(seed: i64, index: i64) -> i64 {
    let mut x = (seed as u64).wrapping_add(
        (index as u64)
            .wrapping_add(1)
            .wrapping_mul(0x9e3779b97f4a7c15),
    );
    x = (x ^ (x >> 30)).wrapping_mul(0xbf58476d1ce4e5b9);
    x = (x ^ (x >> 27)).wrapping_mul(0x94d049bb133111eb);
    (x ^ (x >> 31)) as i64
}

/// A seed that is another one each time, for hosts that begin something new. What
/// follows from it can be repeated: the stream of a program is in its snapshots.
pub fn any_seed() -> i64 {
    use std::hash::BuildHasher;
    // In a browser the state is always the same, and only the time isn't.
    let now = web_time::SystemTime::now().duration_since(web_time::UNIX_EPOCH);
    std::hash::RandomState::new().hash_one(now.map_or(0, |now| now.as_nanos())) as i64
}
/// The same from zero up to one, without one.
fn unit(seed: i64, index: i64) -> f64 {
    ((sample(seed, index) as u64) >> 11) as f64 / 9007199254740992.0
}
/// The next number of the stream of the program, from zero up to `count`,
/// without `count`, which is at most two to the power of 64.
fn below(heap: &mut Heap, count: u128) -> u128 {
    let (seed, position) = heap.next_random_position();
    (u128::from(sample(seed, position) as u64) * count) >> 64
}

pub(super) const FUNCTIONS: &[Export] = exports! {
    "math.sin"(x:"float")->"float"=>unary!(sin,sinf),
    "math.cos"(x:"float")->"float"=>unary!(cos,cosf),
    "math.tan"(x:"float")->"float"=>unary!(tan,tanf),
    "math.asin"(x:"float")->"float"=>unary!(asin,asinf),
    "math.acos"(x:"float")->"float"=>unary!(acos,acosf),
    "math.atan"(x:"float")->"float"=>unary!(atan,atanf),
    "math.exp"(x:"float")->"float"=>unary!(exp,expf),
    "math.exp2"(x:"float")->"float"=>unary!(exp2,exp2f),
    "math.log"(x:"float")->"float"=>unary!(log,logf),
    "math.log2"(x:"float")->"float"=>unary!(log2,log2f),
    "math.log10"(x:"float")->"float"=>unary!(log10,log10f),
    "math.sqrt"(x:"float")->"float"=>unary_hw!(sqrt),
    "math.cbrt"(x:"float")->"float"=>unary!(cbrt,cbrtf),
    "math.floor"(x:"float")->"float"=>unary_hw!(floor),
    "math.ceil"(x:"float")->"float"=>unary_hw!(ceil),
    "math.round"(x:"float")->"float"=>unary!(round,roundf),
    "math.trunc"(x:"float")->"float"=>unary_hw!(trunc),
    "math.abs"(x:"number")->"number"=>|_,a|match a[0]{
        V::Int(n)=>Ok(V::Int(n.wrapping_abs())),
        V::F32(n)=>Ok(f32_value(n.abs())),
        V::F64(n)=>Ok(f64_value(n.abs())),
        _=>Err(Error::Argument(0))
    },
    "math.pick"(items:"list")->"dynamic"=>|heap,a|{
        let V::List(h)=a[0] else{return Err(Error::Argument(0))};
        let len=heap.list(h)?.len();
        if len==0{return Err(Error::Data("empty pick"))}
        let index=below(heap,len as u128) as usize;
        Ok(heap.list(h)?[index].clone())
    },
    "math.atan2"(y:"float",x:"float")->"float"=>binary!(atan2,atan2f),
    "math.pow"(x:"float",y:"float")->"float"=>binary!(pow,powf),
    "math.hypot"(x:"float",y:"float")->"float"=>binary!(hypot,hypotf),
    "random.int"(from:"int",to:"int")->"int"=>|heap,a|{
        let (from,to)=(int(a,0)?,int(a,1)?);
        if from>to{return Err(Error::Data("random.int from above to"))}
        let count=(to as i128-from as i128) as u128+1;
        Ok(V::Int((from as i128+below(heap,count) as i128) as i64))
    },
    "random.float"(from:"float",to:"float")->"float"=>|heap,a|{
        let (from,to)=(support::float(a,0)?,support::float(a,1)?);
        let (seed,position)=heap.next_random_position();
        Ok(f64_value(from+(to-from)*unit(seed,position)))
    },
    "random.pick"(items:"list")->"dynamic"=>|heap,a|{
        let V::List(h)=a[0] else{return Err(Error::Argument(0))};
        let len=heap.list(h)?.len();
        if len==0{return Err(Error::Data("empty pick"))}
        let index=below(heap,len as u128) as usize;
        Ok(heap.list(h)?[index].clone())
    },
    "random.seed"(seed:"int")->"unit"=>|heap,a|{
        heap.seed_random(int(a,0)?);
        Ok(V::Null)
    },
    "random.bits"(seed:"int",index:"int")->"int"=>|_,a|Ok(V::Int(sample(int(a,0)?,int(a,1)?))),
    "random.unit"(seed:"int",index:"int")->"float"=>|_,a|Ok(V::F64(unit(int(a,0)?,int(a,1)?))),
};

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn stream_positions_are_explicit_and_wrapping() {
        assert_eq!(sample(0, -1), 0);
        assert_ne!(sample(0, 1), sample(1, 0));
        let last = sample(i64::MIN, i64::MAX);
        let _ = sample(0, 0);
        assert_eq!(sample(i64::MIN, i64::MAX), last);
    }
}
