//! Lowered code as bytes, and back: how the prelude, lowered when Vela is built, is
//! embedded in it (see `Base::to_bytes`). The format is private to one build of Vela:
//! what writes it is what reads it.

use vela_ir::Type;

/// Bytes being written.
#[derive(Clone, Default)]
pub(crate) struct Writer {
    pub out: Vec<u8>,
}

impl Writer {
    pub fn u8(&mut self, value: u8) {
        self.out.push(value);
    }

    pub fn u16(&mut self, value: u16) {
        self.out.extend_from_slice(&value.to_le_bytes());
    }

    pub fn u32(&mut self, value: u32) {
        self.out.extend_from_slice(&value.to_le_bytes());
    }

    /// `value`, in fewer bytes the smaller it is: one below 128.
    pub fn short(&mut self, mut value: u32) {
        while value >= 0x80 {
            self.u8(value as u8 | 0x80);
            value >>= 7;
        }
        self.u8(value as u8);
    }

    pub fn u64(&mut self, value: u64) {
        self.out.extend_from_slice(&value.to_le_bytes());
    }

    pub fn f64(&mut self, value: f64) {
        self.out.extend_from_slice(&value.to_bits().to_le_bytes());
    }

    pub fn bool(&mut self, value: bool) {
        self.u8(u8::from(value));
    }

    pub fn len(&mut self, len: usize) {
        self.u32(u32::try_from(len).expect("a snapshot list fits a u32"));
    }

    pub fn str(&mut self, text: &str) {
        self.len(text.len());
        self.out.extend_from_slice(text.as_bytes());
    }

    pub fn units(&mut self, units: &[u16]) {
        self.len(units.len());
        for &unit in units {
            self.u16(unit);
        }
    }

    pub fn u32s(&mut self, values: &[u32]) {
        self.len(values.len());
        for &value in values {
            self.u32(value);
        }
    }
}

/// Bytes being read: `None` past their end or at a value they cannot hold.
pub(crate) struct Reader<'a> {
    pub input: &'a [u8],
}

impl<'a> Reader<'a> {
    pub fn bytes(&mut self, len: usize) -> Option<&'a [u8]> {
        let (head, rest) = self.input.split_at_checked(len)?;
        self.input = rest;
        Some(head)
    }

    fn array<const N: usize>(&mut self) -> Option<[u8; N]> {
        self.bytes(N)?.try_into().ok()
    }

    pub fn u8(&mut self) -> Option<u8> {
        Some(self.array::<1>()?[0])
    }

    pub fn u16(&mut self) -> Option<u16> {
        Some(u16::from_le_bytes(self.array()?))
    }

    pub fn u32(&mut self) -> Option<u32> {
        Some(u32::from_le_bytes(self.array()?))
    }

    /// What [Writer::short] wrote.
    pub fn short(&mut self) -> Option<u32> {
        let mut value = 0;
        for shift in (0..u32::BITS).step_by(7) {
            let byte = self.u8()?;
            value |= u32::from(byte & 0x7F) << shift;
            if byte < 0x80 {
                return Some(value);
            }
        }
        None
    }

    pub fn u64(&mut self) -> Option<u64> {
        Some(u64::from_le_bytes(self.array()?))
    }

    pub fn bool(&mut self) -> Option<bool> {
        match self.u8()? {
            0 => Some(false),
            1 => Some(true),
            _ => None,
        }
    }

    pub fn len(&mut self) -> Option<usize> {
        Some(self.u32()? as usize)
    }

    /// What [Writer::str] wrote, in place.
    pub fn text(&mut self) -> Option<&'a str> {
        let len = self.len()?;
        std::str::from_utf8(self.bytes(len)?).ok()
    }

    pub fn string(&mut self) -> Option<String> {
        self.text().map(str::to_string)
    }

    pub fn units(&mut self) -> Option<Vec<u16>> {
        self.records(256, |&pair| u16::from_le_bytes(pair))
    }

    /// What [Writer::u32s] wrote, with room for `room` more.
    pub fn u32s(&mut self, room: usize) -> Option<Vec<u32>> {
        self.records(room, |&four| u32::from_le_bytes(four))
    }

    /// Items of `N` bytes each, with room for `room` more: a list that grows later would be
    /// copied then.
    pub fn records<const N: usize, T>(&mut self, room: usize, item: impl Fn(&[u8; N]) -> T) -> Option<Vec<T>> {
        let len = self.len()?;
        let bytes = self.bytes(len.checked_mul(N)?)?;
        let mut items = Vec::new();
        if items.try_reserve_exact(len + room).is_err() {
            items.reserve_exact(len);
        }
        items.extend(bytes.as_chunks::<N>().0.iter().map(item));
        Some(items)
    }

    /// `count` items read by `item`.
    pub fn list<T>(&mut self, mut item: impl FnMut(&mut Self) -> Option<T>) -> Option<Vec<T>> {
        let len = self.len()?;
        // Not `with_capacity(len)`: a corrupt length must not allocate.
        let mut items = Vec::with_capacity(len.min(self.input.len()));
        for _ in 0..len {
            items.push(item(self)?);
        }
        Some(items)
    }
}

/// The `u32` at `at` of a record.
pub(crate) fn word<const N: usize>(record: &[u8; N], at: usize) -> u32 {
    u32::from_le_bytes([record[at], record[at + 1], record[at + 2], record[at + 3]])
}

/// Up to eight flags in a byte.
pub(crate) fn flags(all: &[bool]) -> u8 {
    all.iter().enumerate().fold(0, |byte, (i, &flag)| byte | u8::from(flag) << i)
}

/// An instruction operand's type.
pub(crate) trait Field: Sized + Copy {
    fn put(self, out: &mut Writer);
    fn get(input: &mut Reader<'_>) -> Option<Self>;
}

impl Field for u16 {
    fn put(self, out: &mut Writer) {
        out.u16(self);
    }
    fn get(input: &mut Reader<'_>) -> Option<Self> {
        input.u16()
    }
}

impl Field for u32 {
    fn put(self, out: &mut Writer) {
        out.u32(self);
    }
    fn get(input: &mut Reader<'_>) -> Option<Self> {
        input.u32()
    }
}

impl Field for i32 {
    fn put(self, out: &mut Writer) {
        out.u32(self as u32);
    }
    fn get(input: &mut Reader<'_>) -> Option<Self> {
        Some(input.u32()? as i32)
    }
}

impl Field for i8 {
    fn put(self, out: &mut Writer) {
        out.u32(self as u8 as u32);
    }
    fn get(input: &mut Reader<'_>) -> Option<Self> {
        Some(input.u32()? as u8 as i8)
    }
}

impl Field for i16 {
    fn put(self, out: &mut Writer) {
        out.u16(self as u16);
    }
    fn get(input: &mut Reader<'_>) -> Option<Self> {
        Some(input.u16()? as i16)
    }
}

impl Field for [u8; crate::value::MAX_SHORT] {
    fn put(self, out: &mut Writer) {
        self.into_iter().for_each(|unit| out.u8(unit));
    }
    fn get(input: &mut Reader<'_>) -> Option<Self> {
        input.bytes(crate::value::MAX_SHORT)?.try_into().ok()
    }
}

impl Field for bool {
    fn put(self, out: &mut Writer) {
        out.bool(self);
    }
    fn get(input: &mut Reader<'_>) -> Option<Self> {
        input.bool()
    }
}

impl Field for crate::load::Plain {
    fn put(self, out: &mut Writer) {
        out.u8(self as u8);
    }
    fn get(input: &mut Reader<'_>) -> Option<Self> {
        let value = input.u8()?;
        [Self::Undefined, Self::Null, Self::False, Self::True].into_iter().find(|&plain| plain as u8 == value)
    }
}

impl Field for Type {
    fn put(self, out: &mut Writer) {
        out.u8(match self {
            Type::Value => 0,
            Type::Number => 1,
            Type::String => 2,
            Type::Boolean => 3,
        });
    }
    fn get(input: &mut Reader<'_>) -> Option<Self> {
        Some(match input.u8()? {
            0 => Type::Value,
            1 => Type::Number,
            2 => Type::String,
            3 => Type::Boolean,
            _ => return None,
        })
    }
}

/// Defines the instruction enum, and its `put` and `get` as snapshot bytes: a tag (the
/// variant's position), then its fields in order.
macro_rules! insns {
    (
        $(#[$meta:meta])*
        $vis:vis enum $name:ident {
            $(
                $(#[$variant_meta:meta])*
                $variant:ident { $($field:ident : $ty:ty),* $(,)? }
            ),* $(,)?
        }
    ) => {
        $(#[$meta])*
        $vis enum $name {
            $(
                $(#[$variant_meta])*
                $variant { $($field: $ty),* },
            )*
        }

        impl $name {
            /// Writes it as snapshot bytes.
            pub(crate) fn put(&self, out: &mut $crate::snapshot::Writer) {
                let mut tag = 0u8;
                $(
                    #[allow(unused_variables)]
                    if let $name::$variant { $($field),* } = *self {
                        out.u8(tag);
                        $($crate::snapshot::Field::put($field, out);)*
                        return;
                    }
                    tag += 1;
                )*
                unreachable!("every instruction is one of the variants: {tag}");
            }

            /// Reads one written by [Self::put].
            pub(crate) fn get(input: &mut $crate::snapshot::Reader<'_>) -> Option<Self> {
                type Read = fn(&mut $crate::snapshot::Reader<'_>) -> Option<$name>;
                const READS: &[Read] = &[
                    $(
                        |input| {
                            let _ = &input;
                            Some($name::$variant { $($field: <$ty as $crate::snapshot::Field>::get(input)?),* })
                        },
                    )*
                ];
                let tag = input.u8()?;
                READS.get(usize::from(tag))?(input)
            }
        }
    };
}

pub(crate) use insns;
