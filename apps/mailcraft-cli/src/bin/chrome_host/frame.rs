use serde_json::Value;
use std::io::{self, Read, Write};

pub(super) const MAX: usize = 1024 * 1024;

pub(super) fn invalid() -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, "invalid shared tab message")
}

pub(super) fn read(input: &mut impl Read) -> io::Result<Option<Value>> {
    let mut header = [0; 4];
    // A clean EOF ends a grant, while EOF partway through a header is a damaged frame.
    if input.read(&mut header[..1])? == 0 {
        return Ok(None);
    }
    input.read_exact(&mut header[1..])?;
    let len = u32::from_ne_bytes(header) as usize;
    if !(1..=MAX).contains(&len) {
        return Err(invalid());
    }
    let mut bytes = vec![0; len];
    input.read_exact(&mut bytes)?;
    serde_json::from_slice(&bytes).map(Some).map_err(|_| invalid())
}

pub(super) fn write(output: &mut impl Write, message: &Value) -> io::Result<()> {
    let payload = serde_json::to_vec(message).map_err(|_| invalid())?;
    if payload.len() > MAX {
        return Err(invalid());
    }
    output.write_all(&(payload.len() as u32).to_ne_bytes())?;
    output.write_all(&payload)?;
    output.flush()
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn native_framing_counts_utf8_bytes_and_leaves_the_next_frame_intact() {
        let first = json!({"value":"廣島"});
        let mut bytes = Vec::new();
        write(&mut bytes, &first).unwrap();
        write(&mut bytes, &Value::Null).unwrap();
        let mut src = bytes.as_slice();
        assert_eq!(read(&mut src).unwrap(), Some(first));
        assert_eq!(read(&mut src).unwrap(), Some(Value::Null));
        assert!(read(&mut src).unwrap().is_none());
    }

    #[test]
    fn invalid_and_truncated_frames_are_rejected_before_processing() {
        for bad in [0u32, MAX as u32 + 1, u32::MAX] {
            assert!(read(&mut bad.to_ne_bytes().as_slice()).is_err());
        }
        for bad in [vec![1], vec![2, 0, 0, 0, 1], [1u32.to_ne_bytes().as_slice(), &[0xff]].concat()] {
            assert!(read(&mut bad.as_slice()).is_err());
        }
        assert!(write(&mut Vec::new(), &json!("a".repeat(MAX))).is_err());
    }
}
