//! Checksummed recovery phrase encoding/decoding for 256-bit wallet entropy.

use crate::{Bip32Error, Seed};

/// 256 distinct, unambiguous lowercase words (one word per byte).
const WORDLIST: [&str; 256] = [
    "acid", "acorn", "acre", "acts", "afar", "affix", "aged", "agent",
    "agile", "aging", "agony", "ahead", "aide", "aids", "aim", "ajar",
    "alarm", "album", "alert", "alike", "alive", "alley", "allot", "allow",
    "alloy", "aloft", "alone", "aloof", "aloud", "alpha", "also", "altar",
    "alter", "amaze", "amber", "amble", "amend", "amid", "amigo", "amino",
    "amiss", "among", "amour", "ample", "amuse", "angel", "anger", "angle",
    "angry", "angst", "ankle", "annex", "annoy", "anvil", "aorta", "apart",
    "apex", "aphid", "apple", "apply", "apron", "aptly", "aqua", "arbor",
    "arena", "argue", "arise", "armed", "armor", "army", "aroma", "array",
    "arrow", "arson", "artsy", "ascot", "ashen", "aside", "asked", "askew",
    "asset", "atlas", "atoll", "atom", "atone", "attic", "audio", "audit",
    "auger", "aunt", "aura", "auto", "avail", "avert", "avid", "avoid",
    "await", "awake", "award", "aware", "awash", "awful", "awoke", "axial",
    "axiom", "axis", "axle", "azure", "bacon", "badge", "badly", "bagel",
    "baggy", "bail", "bait", "bake", "baker", "balm", "banjo", "barge",
    "bark", "barn", "baron", "basal", "base", "basic", "basil", "basin",
    "basis", "batch", "bath", "baton", "bayou", "beach", "bead", "beak",
    "beam", "bean", "bear", "beard", "beast", "beat", "bench", "bend",
    "berry", "berth", "bevel", "bias", "bide", "bike", "bile", "bill",
    "bind", "binge", "bingo", "biome", "birch", "bird", "birth", "bison",
    "bite", "black", "blade", "blame", "bland", "blank", "blast", "blaze",
    "bleak", "bleat", "bleed", "blend", "bless", "blimp", "blind", "blink",
    "bliss", "blitz", "bloat", "blob", "block", "blond", "blood", "bloom",
    "blown", "bluff", "blunt", "blurb", "blurt", "blush", "board", "boast",
    "boat", "body", "bogey", "bogus", "boil", "bold", "bolt", "bomb",
    "bond", "bone", "bonus", "book", "boom", "boost", "booth", "boots",
    "booze", "borax", "bore", "born", "boss", "both", "bough", "bound",
    "bout", "bowl", "boxer", "brace", "braid", "brain", "brake", "brand",
    "brass", "brave", "bravo", "brawl", "brawn", "bread", "break", "breed",
    "bribe", "brick", "bride", "brief", "brim", "brine", "bring", "brink",
    "brisk", "broad", "broil", "broke", "brood", "brook", "broom", "broth",
    "brown", "brush", "brute", "buddy", "budge", "buggy", "bugle", "build",
];

fn checksum_byte(entropy: &[u8; 32]) -> u8 {
    let hash = blake3::hash(entropy);
    hash.as_bytes()[0]
}

/// Encodes 32-byte entropy into a 33-word checksummed recovery phrase.
pub fn encode_recovery_phrase(entropy: &[u8; 32]) -> String {
    let mut words = Vec::with_capacity(33);
    for &b in entropy {
        words.push(WORDLIST[usize::from(b)]);
    }
    words.push(WORDLIST[usize::from(checksum_byte(entropy))]);
    words.join(" ")
}

/// Parses and checksum-verifies a 33-word recovery phrase back into 32-byte entropy.
pub fn decode_recovery_phrase(phrase: &str) -> Result<[u8; 32], Bip32Error> {
    let words: Vec<&str> = phrase.split_whitespace().collect();
    if words.len() != 33 {
        return Err(Bip32Error::InvalidPath(format!(
            "expected 33 recovery words, got {}",
            words.len()
        )));
    }
    let mut entropy = [0u8; 32];
    for (i, w) in words[..32].iter().enumerate() {
        let idx = WORDLIST
            .iter()
            .position(|&candidate| candidate == *w)
            .ok_or_else(|| Bip32Error::InvalidPath(format!("unknown recovery word: {w}")))?;
        entropy[i] = idx as u8;
    }
    let expected_csum = checksum_byte(&entropy);
    let actual_csum = WORDLIST
        .iter()
        .position(|&candidate| candidate == words[32])
        .ok_or_else(|| Bip32Error::InvalidPath(format!("unknown checksum word: {}", words[32])))?
        as u8;
    if expected_csum != actual_csum {
        return Err(Bip32Error::InvalidPath(
            "recovery phrase checksum mismatch".into(),
        ));
    }
    Ok(entropy)
}

/// Derives a [`Seed`] directly from a validated recovery phrase and optional passphrase.
pub fn seed_from_recovery_phrase(phrase: &str, passphrase: &str) -> Result<Seed, Bip32Error> {
    let entropy = decode_recovery_phrase(phrase)?;
    Seed::from_entropy(&entropy, passphrase)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn recovery_phrase_roundtrip_and_checksum() {
        let entropy = [0xA5u8; 32];
        let phrase = encode_recovery_phrase(&entropy);
        assert_eq!(phrase.split_whitespace().count(), 33);
        let decoded = decode_recovery_phrase(&phrase).unwrap();
        assert_eq!(decoded, entropy);

        // Corrupt the last word
        let mut parts: Vec<&str> = phrase.split_whitespace().collect();
        parts[32] = if parts[32] == "acid" { "acorn" } else { "acid" };
        assert!(decode_recovery_phrase(&parts.join(" ")).is_err());
    }
}
