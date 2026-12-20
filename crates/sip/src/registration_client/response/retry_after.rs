use super::RegistrationResponse;
use crate::SipError;
use std::{net::Ipv6Addr, num::NonZeroU32};

const MAX_PARAMETERS: usize = 16;

impl RegistrationResponse {
    pub fn retry_after(&self) -> Result<Option<NonZeroU32>, SipError> {
        let mut values = self.header_values("Retry-After");
        let Some(value) = values.next() else {
            return Ok(None);
        };
        if values.next().is_some() {
            return Err(SipError::InvalidPacket);
        }
        Parser {
            rest: value.as_bytes(),
        }
        .parse()
    }
}

struct Parser<'a> {
    rest: &'a [u8],
}

impl<'a> Parser<'a> {
    fn parse(mut self) -> Result<Option<NonZeroU32>, SipError> {
        self.whitespace();
        let seconds = self.number()?;
        self.whitespace();
        if self.accept(b'(') {
            self.comment()?;
            self.whitespace();
        }
        let mut parameters: Vec<&[u8]> = Vec::with_capacity(MAX_PARAMETERS);
        while let Some(byte) = self.take() {
            if byte != b';' {
                return Err(SipError::InvalidPacket);
            }
            self.whitespace();
            let name = self.token()?;
            if parameters
                .iter()
                .any(|previous| previous.eq_ignore_ascii_case(name))
            {
                return Err(SipError::InvalidPacket);
            }
            if parameters.len() == MAX_PARAMETERS {
                return Err(SipError::Capacity);
            }
            parameters.push(name);
            self.whitespace();
            if self.accept(b'=') {
                self.whitespace();
                if name.eq_ignore_ascii_case(b"duration") {
                    self.number()?;
                } else {
                    self.value()?;
                }
            } else if name.eq_ignore_ascii_case(b"duration") {
                return Err(SipError::InvalidPacket);
            }
            self.whitespace();
        }
        Ok(NonZeroU32::new(seconds))
    }

    fn take(&mut self) -> Option<u8> {
        let (byte, rest) = self.rest.split_first()?;
        self.rest = rest;
        Some(*byte)
    }

    fn accept(&mut self, expected: u8) -> bool {
        let rest = self.rest.strip_prefix(&[expected]);
        self.rest = rest.unwrap_or(self.rest);
        rest.is_some()
    }

    fn span(&mut self, accepted: impl Fn(u8) -> bool) -> &'a [u8] {
        let length = self.rest.iter().take_while(|byte| accepted(**byte)).count();
        let (span, rest) = self.rest.split_at(length);
        self.rest = rest;
        span
    }

    fn whitespace(&mut self) {
        self.span(|byte| matches!(byte, b' ' | b'\t'));
    }

    fn number(&mut self) -> Result<u32, SipError> {
        std::str::from_utf8(self.span(|byte| byte.is_ascii_digit()))?
            .parse()
            .map_err(|_| SipError::InvalidPacket)
    }

    fn token(&mut self) -> Result<&'a [u8], SipError> {
        let token = self.span(|byte| byte.is_ascii_alphanumeric() || b"-.!%*_+`'~".contains(&byte));
        if token.is_empty() {
            return Err(SipError::InvalidPacket);
        }
        Ok(token)
    }

    fn value(&mut self) -> Result<(), SipError> {
        if self.accept(b'"') {
            self.quoted()
        } else if self.accept(b'[') {
            std::str::from_utf8(self.span(|byte| byte != b']'))?
                .parse::<Ipv6Addr>()
                .map_err(|_| SipError::InvalidPacket)?;
            if self.accept(b']') {
                Ok(())
            } else {
                Err(SipError::InvalidPacket)
            }
        } else {
            self.token().map(|_token| ())
        }
    }

    fn escaped(&mut self) -> Result<(), SipError> {
        match self.take() {
            Some(byte) if byte.is_ascii() && !matches!(byte, b'\r' | b'\n') => Ok(()),
            Some(_) | None => Err(SipError::InvalidPacket),
        }
    }

    fn quoted(&mut self) -> Result<(), SipError> {
        while let Some(byte) = self.take() {
            match byte {
                b'"' => return Ok(()),
                b'\\' => self.escaped()?,
                b'\t' | b' '..=b'~' | 0x80..=0xff => {}
                0..=8 | 10..=31 | 0x7f => return Err(SipError::InvalidPacket),
            }
        }
        Err(SipError::InvalidPacket)
    }

    fn comment(&mut self) -> Result<(), SipError> {
        let mut depth = 1_usize;
        while let Some(byte) = self.take() {
            match byte {
                b'(' => depth = depth.checked_add(1).ok_or(SipError::Capacity)?,
                b')' => {
                    depth -= 1;
                    if depth == 0 {
                        return Ok(());
                    }
                }
                b'\\' => self.escaped()?,
                b'\t' | b' '..=b'~' | 0x80..=0xff => {}
                0..=8 | 10..=31 | 0x7f => return Err(SipError::InvalidPacket),
            }
        }
        Err(SipError::InvalidPacket)
    }
}
