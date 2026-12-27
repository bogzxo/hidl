//! What a test printed, for its line of JSON. The end of it is kept, as that stands closest to what went wrong.
use std::{
    collections::VecDeque,
    io::{self, Write},
    sync::{Arc, Mutex, PoisonError},
};

const LINES: usize = 200;
const BYTES: usize = 16 << 10;

/// Every clone is of the same text, so a test that never ends can be told with what it said until then.
#[derive(Clone, Default)]
pub(super) struct Printed(Arc<Mutex<Tail>>);

#[derive(Default)]
struct Tail {
    kept: VecDeque<u8>,
    is_cut: bool,
}

impl Write for Printed {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        let mut tail = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        tail.kept.extend(&bytes[bytes.len().saturating_sub(BYTES)..]);
        let more = tail.kept.len().saturating_sub(BYTES);
        tail.kept.drain(..more);
        tail.is_cut |= more > 0 || bytes.len() > BYTES;
        Ok(bytes.len())
    }
    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

impl Printed {
    /// Whole lines, or nothing if the test printed nothing.
    pub(super) fn text(&self) -> Option<String> {
        let mut tail = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        let is_cut = tail.is_cut;
        let mut kept: &[u8] = tail.kept.make_contiguous();
        if is_cut {
            let next = kept.iter().position(|&byte| byte == b'\n').map(|end| end + 1).filter(|&next| next < kept.len());
            // One line that is longer than all that is kept begins at its next letter.
            let letter = || kept.iter().position(|byte| byte & 0xC0 != 0x80);
            kept = &kept[next.or_else(letter).unwrap_or(0)..];
        }
        let text = String::from_utf8_lossy(kept);
        let text = text.trim_end_matches(['\n', '\r']);
        let lines = text.lines().count();
        let lines: Vec<&str> = text.lines().skip(lines.saturating_sub(LINES)).collect();
        (!lines.is_empty()).then(|| lines.join("\n"))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn of(parts: &[&str]) -> Option<String> {
        let mut printed = Printed::default();
        parts.iter().for_each(|part| printed.write_all(part.as_bytes()).unwrap());
        printed.text()
    }

    #[test]
    fn the_end_of_a_long_text_is_kept_in_whole_lines() {
        assert_eq!(of(&[]), None);
        assert_eq!(of(&["one\n", "", "two", "\n"]).as_deref(), Some("one\ntwo"));
        let many: String = (0..1000).map(|n| format!("{n}\n")).collect();
        let last = of(&[&many]).unwrap();
        assert!(last.starts_with("800\n801\n") && last.ends_with("\n999") && last.lines().count() == LINES, "{last}");
        // Lines of 300 bytes, of which fewer fit than are asked for.
        let wide: Vec<String> = (0..100).map(|n| format!("{n:03}{}\n", "ä".repeat(148))).collect();
        let parts: Vec<&str> = wide.iter().map(String::as_str).collect();
        for last in [of(&parts), of(&[&wide.concat()])] {
            let last = last.unwrap();
            assert!(last.len() <= BYTES && last.len() > BYTES - 600 && last.ends_with(wide[99].trim_end()), "{}", last.len());
            assert!(last.lines().all(|line| line.len() == 299) && !last.contains('\u{fffd}'));
        }
        let one = of(&["x", &"ä".repeat(BYTES)]).unwrap();
        assert!(one.len() >= BYTES - 1 && one.chars().all(|c| c == 'ä'));
    }
}
