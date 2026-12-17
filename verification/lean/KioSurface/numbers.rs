use std::io;
enum Role {
    F32,
    F64,
    Other,
}

include!("numeric.rs");

fn main() {
    let mut rows = 0;
    for line in io::stdin().lines() {
        let line = line.unwrap();
        let fields: Vec<_> = line.split_whitespace().collect();
        let [width, text, bits] = fields[..] else {
            panic!("invalid witness")
        };
        let bits: u64 = bits.parse().unwrap();
        let (role, expected) = match width {
            "32" => (
                Role::F32,
                f64::from(f32::from_bits(u32::try_from(bits).unwrap())),
            ),
            "64" => (Role::F64, f64::from_bits(bits)),
            _ => panic!("invalid width"),
        };
        let decimal = float_decimal(role, text);
        if expected.is_finite() {
            let token = decimal.unwrap();
            let host = token.parse::<f64>().unwrap();
            assert_eq!(host.to_bits(), expected.to_bits(), "{text} at {width}");
            if width == "32" {
                assert_eq!(
                    u64::from(token.parse::<f32>().unwrap().to_bits()),
                    bits,
                    "{text}"
                );
            }
        } else {
            assert!(decimal.is_none(), "{text} at {width}");
        }
        rows += 1;
    }
    assert_eq!(rows, (255 + 2047) * 3 * 3 * 2);
}
