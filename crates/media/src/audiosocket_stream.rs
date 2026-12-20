use crate::{AudioSocket, MediaError, MAX_SAMPLES};

const HEADER: usize = 3;

pub struct AudioSocketDecoder {
    bytes: [u8; MAX_SAMPLES * 2 + HEADER],
    filled: usize,
}

impl Default for AudioSocketDecoder {
    fn default() -> Self {
        Self::new()
    }
}

impl AudioSocketDecoder {
    pub const fn new() -> Self {
        Self {
            bytes: [0; MAX_SAMPLES * 2 + HEADER],
            filled: 0,
        }
    }

    pub const fn is_empty(&self) -> bool {
        self.filled == 0
    }

    fn fill(&mut self, input: &[u8], length: usize) -> usize {
        let missing = self.bytes.get_mut(self.filled..length);
        let missing = missing.unwrap_or_default();
        let count = missing.len().min(input.len());
        missing[..count].copy_from_slice(&input[..count]);
        self.filled += count;
        count
    }

    pub fn push(&mut self, input: &[u8]) -> Result<(usize, Option<AudioSocket>), MediaError> {
        let header = self.fill(input, HEADER);
        if self.filled < HEADER {
            return Ok((header, None));
        }
        let length = HEADER + usize::from(u16::from_be_bytes([self.bytes[1], self.bytes[2]]));
        if length > self.bytes.len() {
            return Err(MediaError::Capacity);
        }
        let consumed = header + self.fill(&input[header..], length);
        if self.filled < length {
            return Ok((consumed, None));
        }
        let message = AudioSocket::parse(&self.bytes[..length])?;
        self.filled = 0;
        Ok((consumed, Some(message)))
    }
}

#[cfg(test)]
mod tests {
    use super::AudioSocketDecoder;

    #[test]
    fn input_fills_a_message_up_to_its_length() {
        let mut decoder = AudioSocketDecoder::new();
        assert_eq!(decoder.fill(&[1, 2], 3), 2);
        assert_eq!(decoder.fill(&[3, 4, 5], 3), 1);
        assert_eq!(decoder.fill(&[4, 5], 3), 0);
        assert_eq!(decoder.fill(&[4, 5, 6], 5), 2);
        assert_eq!(decoder.bytes[..6], [1, 2, 3, 4, 5, 0]);
        assert_eq!(decoder.filled, 5);
    }
}
