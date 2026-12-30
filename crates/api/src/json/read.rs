//! Reads a request body into its type, a table of fields declared with [`body!`].
//!
//! Strict: exactly one value and nothing after it; no unknown, repeated or missing field; integers
//! only. An escape in a field name is not decoded, so such a name is unknown. Total: any bytes give a
//! value or `None`. Nesting follows the type that is read, never the body.

use evse_core::measurement::{parse_raw, PayloadError};

/// Something a JSON value is read into. After a `None` it may hold a part of the value: only
/// [`crate::route::parse`] gives a value out, and only when the whole body is good.
pub(crate) trait Read {
    fn read(&mut self, r: &mut Reader<'_>) -> Option<()>;
}

/// One field of an object.
pub(crate) struct Field<'f> {
    pub name: &'static str,
    /// A body without it is refused.
    pub required: bool,
    pub seen: bool,
    pub into: &'f mut dyn Read,
}

/// Reads `body`, which is exactly one value.
#[inline(never)]
pub(crate) fn read(body: &[u8], into: &mut dyn Read) -> Option<()> {
    let mut r = Reader { rest: body };
    into.read(&mut r)?;
    r.peek().is_none().then_some(())
}

pub(crate) struct Reader<'b> {
    rest: &'b [u8],
}

impl<'b> Reader<'b> {
    /// The next byte that is not white space, which stays next.
    fn peek(&mut self) -> Option<u8> {
        while let [b' ' | b'\n' | b'\t' | b'\r', rest @ ..] = self.rest {
            self.rest = rest;
        }
        self.rest.first().copied()
    }

    /// Takes `text` if it comes next.
    #[inline(never)]
    fn take(&mut self, text: &[u8]) -> bool {
        self.peek();
        let rest = self.rest.strip_prefix(text);
        self.rest = rest.unwrap_or(self.rest);
        rest.is_some()
    }

    /// The text between the quotes, its escapes not decoded.
    pub fn string(&mut self) -> Option<&'b str> {
        if !self.take(b"\"") {
            return None;
        }
        let mut escaped = false;
        let end = self.rest.iter().position(|&b| {
            let ends = b == b'"' && !escaped;
            escaped = b == b'\\' && !escaped;
            ends
        })?;
        let (text, rest) = self.rest.split_at_checked(end)?;
        self.rest = rest.strip_prefix(b"\"")?;
        core::str::from_utf8(text).ok()
    }

    /// Digits, without a leading zero. What cannot follow them, as a fraction, is refused by the
    /// caller, which expects the end of the value.
    fn digits(&mut self) -> Option<u64> {
        let len = self.rest.iter().take_while(|b| b.is_ascii_digit()).count();
        let (digits, rest) = self.rest.split_at_checked(len)?;
        self.rest = rest;
        if matches!(digits, [] | [b'0', _, ..]) {
            return None;
        }
        digits.iter().try_fold(0u64, |value, digit| {
            value.checked_mul(10)?.checked_add(u64::from(digit - b'0'))
        })
    }

    /// The text of a number, for [`parse_raw`], which checks all but the leading zero that JSON
    /// refuses. An exponent is left to the caller, which expects the end of the value.
    fn number(&mut self) -> Option<&'b [u8]> {
        self.peek();
        let is_part = |b: &&u8| matches!(b, b'0'..=b'9' | b'-' | b'.');
        let len = self.rest.iter().take_while(is_part).count();
        let (text, rest) = self.rest.split_at_checked(len)?;
        self.rest = rest;
        let digits = text.strip_prefix(b"-").unwrap_or(text);
        (!matches!(digits, [b'0', b'0'..=b'9', ..])).then_some(text)
    }

    /// The items between `open` and `close`, separated by commas.
    pub fn items(
        &mut self,
        open: &[u8],
        close: &[u8],
        item: &mut dyn FnMut(&mut Self) -> Option<()>,
    ) -> Option<()> {
        if !self.take(open) {
            return None;
        }
        if self.take(close) {
            return Some(());
        }
        loop {
            item(self)?;
            if self.take(close) {
                return Some(());
            }
            if !self.take(b",") {
                return None;
            }
        }
    }

    pub fn object(&mut self, fields: &mut [Field<'_>]) -> Option<()> {
        self.items(b"{", b"}", &mut |r| {
            let name = r.string()?;
            let field = fields.iter_mut().find(|f| f.name == name)?;
            if field.seen || !r.take(b":") {
                return None;
            }
            field.seen = true;
            field.into.read(r)
        })?;
        fields.iter().all(|f| f.seen || !f.required).then_some(())
    }
}

impl Read for u64 {
    fn read(&mut self, r: &mut Reader<'_>) -> Option<()> {
        r.peek();
        *self = r.digits()?;
        Some(())
    }
}

impl Read for u32 {
    fn read(&mut self, r: &mut Reader<'_>) -> Option<()> {
        r.peek();
        *self = r.digits()?.try_into().ok()?;
        Some(())
    }
}

impl Read for i32 {
    fn read(&mut self, r: &mut Reader<'_>) -> Option<()> {
        let negative = r.take(b"-");
        let magnitude = i64::try_from(r.digits()?).ok()?;
        let value = if negative { -magnitude } else { magnitude };
        *self = value.try_into().ok()?;
        Some(())
    }
}

/// A sensor value in thousandths, read as [`parse_raw`] reads an MQTT payload; `None` beyond what it
/// can hold.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
#[cfg_attr(test, derive(serde::Serialize))]
pub(crate) struct Milli(pub Option<i32>);

impl Read for Milli {
    fn read(&mut self, r: &mut Reader<'_>) -> Option<()> {
        self.0 = match parse_raw(r.number()?) {
            Ok(value) => Some(value),
            Err(PayloadError::OutOfRange) => None,
            Err(_) => return None,
        };
        Some(())
    }
}

impl Read for bool {
    fn read(&mut self, r: &mut Reader<'_>) -> Option<()> {
        *self = r.take(b"true");
        (*self || r.take(b"false")).then_some(())
    }
}

/// A value or `null`.
impl<T: Read + Default> Read for Option<T> {
    fn read(&mut self, r: &mut Reader<'_>) -> Option<()> {
        *self = None;
        if r.take(b"null") {
            return Some(());
        }
        Present(self).read(r)
    }
}

/// The value of an optional field, which is absent rather than `null`.
pub(crate) struct Present<'v, T>(pub &'v mut Option<T>);

impl<T: Read + Default> Read for Present<'_, T> {
    fn read(&mut self, r: &mut Reader<'_>) -> Option<()> {
        self.0.insert(T::default()).read(r)
    }
}

/// More than `N` items are refused.
impl<T: Read + Default, const N: usize> Read for heapless::Vec<T, N> {
    fn read(&mut self, r: &mut Reader<'_>) -> Option<()> {
        self.clear();
        r.items(b"[", b"]", &mut |r| {
            let mut item = T::default();
            item.read(r)?;
            self.push(item).ok()
        })
    }
}

/// Declares body types with the table that each is read by, so that no field can be in one and not
/// in the other. A field is required, `null` included where its type is an `Option`, unless it ends
/// in:
/// - `= optional`: absent is `None`, and `null` is a wrong type;
/// - `= default`: absent is the default of its type.
macro_rules! body {
    ($(
        $(#[$meta:meta])*
        $vis:vis struct $name:ident {
            $($(#[$field_meta:meta])* pub $field:ident: $type:ty $(= $absent:ident)?,)*
        }
    )*) => {$(
        $(#[$meta])*
        #[derive(Debug, Default)]
        #[cfg_attr(test, derive(serde::Serialize))]
        $vis struct $name {
            $($(#[$field_meta])* pub $field: $type,)*
        }

        impl $crate::json::Read for $name {
            fn read(&mut self, r: &mut $crate::json::Reader<'_>) -> Option<()> {
                r.object(&mut [$($crate::json::Field {
                    name: stringify!($field),
                    required: $crate::json::body!(@required $($absent)?),
                    seen: false,
                    into: $crate::json::body!(@into self.$field, $($absent)?),
                }),*])
            }
        }
    )*};
    (@required) => { true };
    (@required $absent:ident) => { false };
    (@into $field:expr, optional) => { &mut $crate::json::Present(&mut $field) };
    (@into $field:expr, $(default)?) => { &mut $field };
}
pub(crate) use body;

#[cfg(test)]
mod reference;
#[cfg(test)]
mod tests;
