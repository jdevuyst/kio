// Fold a sequence of UTF-8 fields with FNV-1a. The separator cannot occur
// in a field. Mix the seed in with the SplitMix64 finalizer so even small
// pools use information from the full key. No process or thread RNG state.
pub(crate) fn draw<'a>(seed: u32, fields: impl Iterator<Item = &'a str>) -> u64 {
    let mut hash = 0xcbf2_9ce4_8422_2325u64;
    for field in fields {
        for byte in field.bytes().chain([0xff]) {
            hash = (hash ^ u64::from(byte)).wrapping_mul(0x100_0000_01b3);
        }
    }
    let mut z = hash.wrapping_add(u64::from(seed));
    z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
    z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
    z ^ (z >> 31)
}
