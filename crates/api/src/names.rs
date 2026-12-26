//! Wire names that stay in flash (change `m3-vehicle-data` 4.1).
//!
//! On the esp32 the linker script of `esp-hal` puts in static RAM what LLVM files as a lookup table
//! (a `match` that gives a string is one, once per place where it is inlined) or as a constant of
//! a fixed size (a text of 4, 8, 16 or 32 B). These two macros give neither.

/// The text, held in flash: one that ends with a zero byte is filed as a C string, not as a
/// constant of a fixed size.
macro_rules! flash {
    ($text:literal) => {
        const {
            let text: &str = concat!($text, "\0");
            text.split_at(text.len() - 1).0
        }
    };
}

/// `names!(value, Enum { Variant => "name", … })`: the name of the variant, from a table in flash.
/// Every variant is listed, with its fields left out. In the order of the enum: the `match` is then
/// the variant's own number and needs no table either; another order only costs one.
macro_rules! names {
    ($value:expr, $enum:ident { $($variant:ident => $name:literal,)+ }) => {{
        enum Row {
            $($variant,)+
        }
        static NAMES: [&str; [$($name,)+].len()] = [$(flash!($name),)+];
        NAMES[match $value {
            $($enum::$variant { .. } => Row::$variant as usize,)+
        }]
    }};
}

#[cfg(test)]
mod tests {
    enum Sample {
        Unit,
        Tuple(()),
        Struct { _at: u8 },
    }

    #[test]
    fn each_variant_has_its_name_whatever_the_order_of_the_list() {
        let name = |s: Sample| {
            names!(s, Sample {
                Struct => "struct",
                Unit => "unit",
                Tuple => "a tuple of 16 B.",
            })
        };
        assert_eq!(name(Sample::Unit), "unit");
        assert_eq!(name(Sample::Tuple(())), "a tuple of 16 B.");
        assert_eq!(name(Sample::Struct { _at: 1 }), "struct");
    }
}
