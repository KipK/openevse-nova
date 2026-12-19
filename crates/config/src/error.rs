/// The bounds a refused field must respect.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Bounds {
    /// Inclusive numeric range, in the field's unit.
    Range { min: u64, max: u64 },
    /// Inclusive length range in bytes; the field may be empty only when `min` is 0.
    Length { min: usize, max: usize },
    /// Format rule, described for the user.
    Format(&'static str),
    /// The only values allowed, in the field's unit.
    OneOf(&'static [u64]),
}

/// A value refused by validation: names the field and its bounds (spec "Installer and
/// system settings are validated").
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct FieldError {
    pub field: &'static str,
    pub bounds: Bounds,
}

impl FieldError {
    pub(crate) fn range(field: &'static str, min: u64, max: u64) -> FieldError {
        FieldError {
            field,
            bounds: Bounds::Range { min, max },
        }
    }
    pub(crate) fn length(field: &'static str, min: usize, max: usize) -> FieldError {
        FieldError {
            field,
            bounds: Bounds::Length { min, max },
        }
    }
    pub(crate) fn one_of(field: &'static str, values: &'static [u64]) -> FieldError {
        FieldError {
            field,
            bounds: Bounds::OneOf(values),
        }
    }
    pub(crate) fn format(field: &'static str, rule: &'static str) -> FieldError {
        FieldError {
            field,
            bounds: Bounds::Format(rule),
        }
    }
}

/// Why stored bytes are unreadable. Every variant means "unreadable" to the manager
/// (design D4); the distinction is for warnings and tests.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DecodeError {
    TooShort,
    TooLong,
    BadCrc,
    /// The key inside the envelope is not the key the record was stored under.
    WrongKey,
    /// A version at or below [`current_version`](crate::current_version) of its kind that was never
    /// released (today only 0).
    UnknownVersion(u8),
    /// A version above the highest known one (downgrade); the record is replaced by the
    /// next write of its domain, except credentials (design D4).
    NewerVersion(u8),
    /// The payload is not valid postcard for that version, or has trailing bytes.
    Payload,
    /// The payload decoded but a value is outside its absolute range.
    Invalid(FieldError),
}
