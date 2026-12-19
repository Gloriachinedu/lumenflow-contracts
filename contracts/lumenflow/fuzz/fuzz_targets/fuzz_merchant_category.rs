#![no_main]

use libfuzzer_sys::fuzz_target;
use lumenflow::helper::validate_merchant_category;
use lumenflow::errors::PaymentError;

/// All valid merchant category values accepted by `validate_merchant_category`.
const VALID_CATEGORIES: &[&str] = &[
    "5411", // Grocery stores
    "5812", // Eating places and restaurants
    "5999", // Miscellaneous retail
    "6011", // ATM / financial institutions
    "7011", // Hotels and lodging
    "4111", // Transportation
    "5311", // Department stores
    "5732", // Electronics stores
    "5912", // Drug stores and pharmacies
    "7995", // Gambling / entertainment
];

fuzz_target!(|data: &[u8]| {
    // The fuzzer must never panic or loop forever on arbitrary input,
    // including invalid UTF-8 byte sequences.
    let result = validate_merchant_category(data);

    match result {
        Ok(category) => {
            // Any accepted category must be one of the known valid categories.
            assert!(
                VALID_CATEGORIES.contains(&category.as_str()),
                "validate_merchant_category accepted unexpected category: {:?}",
                category
            );
        }
        Err(err) => {
            // Invalid inputs must return PaymentError::InvalidMerchantCategory.
            assert_eq!(
                err,
                PaymentError::InvalidMerchantCategory,
                "validate_merchant_category returned unexpected error for input: {:?}",
                data
            );
        }
    }
});

/// Seed corpus entries for the fuzzer.
///
/// The corpus includes:
/// - the empty string
/// - all valid categories
/// - random byte sequences (including invalid UTF-8)
#[allow(dead_code)]
fn seed_corpus() -> Vec<Vec<u8>> {
    let mut corpus: Vec<Vec<u8>> = Vec::new();

    // Empty string
    corpus.push(Vec::new());

    // All valid categories
    for category in VALID_CATEGORIES {
        corpus.push(category.as_bytes().to_vec());
    }

    // Random byte sequences, including invalid UTF-8
    corpus.push(vec![0x00, 0x01, 0x02, 0x03]);
    corpus.push(vec![0xFF, 0xFE, 0xFD, 0xFC]);
    corpus.push(vec![0x80, 0x81, 0x82, 0x83]);
    corpus.push(vec![0xC0, 0xAF]); // Overlong encoding
    corpus.push(vec![0xED, 0xA0, 0x80]); // UTF-16 surrogate
    corpus.push(vec![0xF4, 0x90, 0x80, 0x80]); // Out of range
    corpus.push(b"5411\x00".to_vec());
    corpus.push(b" 5411 ".to_vec());
    corpus.push(b"5411\n".to_vec());
    corpus.push(b"9999".to_vec());
    corpus.push(b"abc".to_vec());
    corpus.push(b"-1".to_vec());
    corpus.push(b"0".to_vec());
    corpus.push(b"54115411".to_vec());

    // Deterministic pseudo-random byte sequences
    let mut state: u64 = 0x9E3779B97F4A7C15;
    for _ in 0..64 {
        let mut bytes = Vec::with_capacity(16);
        for _ in 0..16 {
            state ^= state << 13;
            state ^= state >> 7;
            state ^= state << 17;
            bytes.push((state & 0xFF) as u8);
        }
        corpus.push(bytes);
    }

    corpus
}
```

Note: The CI wiring for running 1,000,000 iterations is typically configured in the workflow file (e.g., `.github/workflows/fuzz.yml`) with `-runs=1000000`, which is outside the scope of this single source file. The `seed_corpus` function above documents and provides the required seed inputs; to persist them as an on-disk corpus, write each entry to `fuzz/corpus/fuzz_merchant_category/` (e.g., via a small helper or build script).