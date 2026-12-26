//! Writes a document into the caller's buffer: the [`serde::Serializer`] behind the `Serialize`
//! derives. No step reports that the room is short: it is noted, and told once by [`to_slice`], so
//! that the derived code is only the list of the fields.

use core::fmt;

use serde::ser::{self, Impossible, Serialize};

use crate::render::BufferFull;

/// The length written into `buf`.
pub(crate) fn to_slice<T: Serialize>(value: &T, buf: &mut [u8]) -> Result<usize, BufferFull> {
    let mut w = Writer {
        buf: &mut *buf,
        len: 0,
        full: false,
    };
    let written = value.serialize(&mut w);
    let result = match written {
        Ok(()) if !w.full => Ok(w.len),
        _ => Err(BufferFull),
    };
    #[cfg(test)]
    tests::assert_written_as_by_the_reference(value, buf, result);
    result
}

/// Also what serde gets for a value that no document has. No step returns it for a short room.
impl ser::Error for BufferFull {
    fn custom<T: fmt::Display>(_: T) -> Self {
        BufferFull
    }
}

impl ser::StdError for BufferFull {}

impl fmt::Display for BufferFull {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("buffer full")
    }
}

type Done = Result<(), BufferFull>;

struct Writer<'b> {
    buf: &'b mut [u8],
    len: usize,
    full: bool,
}

impl Writer<'_> {
    #[inline(never)]
    fn put(&mut self, bytes: &[u8]) {
        let end = self.len + bytes.len();
        match self.buf.get_mut(self.len..end) {
            Some(room) => {
                room.copy_from_slice(bytes);
                self.len = end;
            }
            None => self.full = true,
        }
    }

    /// The comma before an item, unless it is the first one: only then is the last byte an opening
    /// bracket, because a string ends in its quote.
    #[inline(never)]
    fn separate(&mut self) {
        let written = self.buf.get(..self.len).unwrap_or_default();
        if !matches!(written, [.., b'{' | b'[']) {
            self.put(b",");
        }
    }

    #[inline(never)]
    fn name(&mut self, name: &str) {
        self.separate();
        self.put(b"\"");
        self.put(name.as_bytes());
        self.put(b"\":");
    }

    fn text(&mut self, text: &str) {
        self.put(b"\"");
        for b in text.bytes() {
            match b {
                b'"' => self.put(b"\\\""),
                b'\\' => self.put(b"\\\\"),
                0x08 => self.put(b"\\b"),
                b'\t' => self.put(b"\\t"),
                b'\n' => self.put(b"\\n"),
                0x0c => self.put(b"\\f"),
                b'\r' => self.put(b"\\r"),
                0..=0x1f => {
                    self.put(if b < 0x10 { b"\\u000" } else { b"\\u001" });
                    self.put(&[b"0123456789ABCDEF"[usize::from(b % 16)]]);
                }
                _ => self.put(&[b]),
            }
        }
        self.put(b"\"");
    }

    fn number(&mut self, negative: bool, mut magnitude: u64) {
        if negative {
            self.put(b"-");
        }
        // As many as `u64::MAX` has.
        let mut digits = [0; 20];
        let mut first = digits.len();
        for (at, digit) in digits.iter_mut().enumerate().rev() {
            *digit = b'0' + (magnitude % 10) as u8;
            magnitude /= 10;
            first = at;
            if magnitude == 0 {
                break;
            }
        }
        self.put(digits.get(first..).unwrap_or_default());
    }
}

/// An object or an array being written.
struct Items<'w, 'b> {
    w: &'w mut Writer<'b>,
    close: &'static [u8],
}

impl<'w, 'b> Items<'w, 'b> {
    fn object(w: &'w mut Writer<'b>) -> Self {
        w.put(b"{");
        Items { w, close: b"}" }
    }

    fn array(w: &'w mut Writer<'b>) -> Self {
        w.put(b"[");
        Items { w, close: b"]" }
    }
}

impl ser::SerializeStruct for Items<'_, '_> {
    type Ok = ();
    type Error = BufferFull;

    fn serialize_field<T: Serialize + ?Sized>(&mut self, name: &'static str, value: &T) -> Done {
        self.w.name(name);
        value.serialize(&mut *self.w)
    }

    fn end(self) -> Done {
        self.w.put(self.close);
        Ok(())
    }
}

impl ser::SerializeSeq for Items<'_, '_> {
    type Ok = ();
    type Error = BufferFull;

    fn serialize_element<T: Serialize + ?Sized>(&mut self, value: &T) -> Done {
        self.w.separate();
        value.serialize(&mut *self.w)
    }

    fn end(self) -> Done {
        self.w.put(self.close);
        Ok(())
    }
}

/// The kinds of value that no document has.
macro_rules! refused {
    ($($name:ident($type:ty),)*) => {
        $(fn $name(self, _: $type) -> Done {
            Err(BufferFull)
        })*
    };
}

impl<'w, 'b> ser::Serializer for &'w mut Writer<'b> {
    type Ok = ();
    type Error = BufferFull;
    type SerializeStruct = Items<'w, 'b>;
    type SerializeSeq = Items<'w, 'b>;
    type SerializeTuple = Impossible<(), BufferFull>;
    type SerializeTupleStruct = Impossible<(), BufferFull>;
    type SerializeTupleVariant = Impossible<(), BufferFull>;
    type SerializeStructVariant = Impossible<(), BufferFull>;
    type SerializeMap = Impossible<(), BufferFull>;

    fn serialize_struct(self, _: &'static str, _: usize) -> Result<Items<'w, 'b>, BufferFull> {
        Ok(Items::object(self))
    }

    fn serialize_seq(self, _: Option<usize>) -> Result<Items<'w, 'b>, BufferFull> {
        Ok(Items::array(self))
    }

    fn serialize_str(self, v: &str) -> Done {
        self.text(v);
        Ok(())
    }

    fn serialize_unit_variant(self, _: &'static str, _: u32, variant: &'static str) -> Done {
        self.serialize_str(variant)
    }

    fn serialize_bool(self, v: bool) -> Done {
        self.put(if v { b"true" } else { b"false" });
        Ok(())
    }

    fn serialize_none(self) -> Done {
        self.put(b"null");
        Ok(())
    }

    fn serialize_some<T: Serialize + ?Sized>(self, value: &T) -> Done {
        value.serialize(self)
    }

    fn serialize_u64(self, v: u64) -> Done {
        self.number(false, v);
        Ok(())
    }

    fn serialize_u32(self, v: u32) -> Done {
        self.serialize_u64(v.into())
    }

    fn serialize_u16(self, v: u16) -> Done {
        self.serialize_u64(v.into())
    }

    fn serialize_u8(self, v: u8) -> Done {
        self.serialize_u64(v.into())
    }

    fn serialize_i64(self, v: i64) -> Done {
        self.number(v < 0, v.unsigned_abs());
        Ok(())
    }

    fn serialize_i32(self, v: i32) -> Done {
        self.serialize_i64(v.into())
    }

    fn serialize_i16(self, v: i16) -> Done {
        self.serialize_i64(v.into())
    }

    fn serialize_i8(self, v: i8) -> Done {
        self.serialize_i64(v.into())
    }

    refused! {
        serialize_f32(f32),
        serialize_f64(f64),
        serialize_char(char),
        serialize_bytes(&[u8]),
        serialize_unit_struct(&'static str),
    }

    fn serialize_unit(self) -> Done {
        Err(BufferFull)
    }

    fn collect_str<T: fmt::Display + ?Sized>(self, _: &T) -> Done {
        Err(BufferFull)
    }

    fn serialize_newtype_struct<T: Serialize + ?Sized>(self, _: &'static str, _: &T) -> Done {
        Err(BufferFull)
    }

    fn serialize_newtype_variant<T: Serialize + ?Sized>(
        self,
        _: &'static str,
        _: u32,
        _: &'static str,
        _: &T,
    ) -> Done {
        Err(BufferFull)
    }

    fn serialize_tuple(self, _: usize) -> Result<Self::SerializeTuple, BufferFull> {
        Err(BufferFull)
    }

    fn serialize_tuple_struct(
        self,
        _: &'static str,
        _: usize,
    ) -> Result<Self::SerializeTupleStruct, BufferFull> {
        Err(BufferFull)
    }

    fn serialize_tuple_variant(
        self,
        _: &'static str,
        _: u32,
        _: &'static str,
        _: usize,
    ) -> Result<Self::SerializeTupleVariant, BufferFull> {
        Err(BufferFull)
    }

    fn serialize_struct_variant(
        self,
        _: &'static str,
        _: u32,
        _: &'static str,
        _: usize,
    ) -> Result<Self::SerializeStructVariant, BufferFull> {
        Err(BufferFull)
    }

    fn serialize_map(self, _: Option<usize>) -> Result<Self::SerializeMap, BufferFull> {
        Err(BufferFull)
    }
}

#[cfg(test)]
mod tests;
