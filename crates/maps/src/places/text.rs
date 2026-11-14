//! One way of reading text, for the names indexed and the queries typed, so the two meet:
//!
//! - **Normalised:** lower case, accents and Arabic-script diacritics gone, the Arabic forms
//!   of Urdu letters (ي ك ه) folded into the Urdu ones, Urdu and Arabic digits made 0-9.
//! - **Split** on anything that isn't a letter or digit, and between letters and digits, so an
//!   Islamabad sector reads the same however it's typed: `G-9/4`, `g9 4`, `G 9-4`.
//! - **Synonyms:** each word is also indexed in a canonical form (`street`, `st` and `str` are
//!   all `st`), so either spelling finds the other.
//! - **Sound keys:** a consonant skeleton that Latin and Urdu spellings share (`lahore` and
//!   لاہور are both `lr`), so a name written only in Urdu is found by typing it in English.

use unicode_normalization::UnicodeNormalization;
use unicode_normalization::char::is_combining_mark;

/// Prefixes of a word are indexed from this many letters (one letter would match everything).
pub const MIN_PREFIX: usize = 2;
/// … up to this many: longer words match by their full form or by typo tolerance.
pub const MAX_PREFIX: usize = 15;

fn fold(c: char) -> Option<char> {
    if is_combining_mark(c) {
        return None;
    }
    Some(match c {
        // Arabic forms of Urdu letters, and the yeh and heh variants.
        'ي' | 'ى' | 'ې' | 'ۍ' => 'ی',
        'ك' => 'ک',
        'ه' | 'ة' | 'ۀ' | 'ە' => 'ہ',
        'أ' | 'إ' | 'آ' | 'ٱ' => 'ا',
        'ؤ' => 'و',
        // Tatweel, zero-width joiners and direction marks: inside words, not between them.
        'ـ'
        | '\u{200b}'..='\u{200f}'
        | '\u{202a}'..='\u{202e}'
        | '\u{2066}'..='\u{2069}'
        | '\u{feff}' => return None,
        '٠'..='٩' => char::from(b'0' + (c as u32 - '٠' as u32) as u8),
        '۰'..='۹' => char::from(b'0' + (c as u32 - '۰' as u32) as u8),
        _ => c,
    })
}

/// `text` without direction marks and zero-width characters (some names carry them).
pub fn clean(text: &str) -> String {
    text.chars()
        .filter(|c| {
            !matches!(c, '\u{200b}'..='\u{200f}' | '\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{2069}' | '\u{feff}')
        })
        .collect::<String>()
        .trim()
        .to_owned()
}

/// The words of `text`, normalised (see the module docs).
pub fn tokens(text: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut cur = String::new();
    let mut cur_digit = false;
    let flush = |cur: &mut String, out: &mut Vec<String>| {
        if !cur.is_empty() {
            out.push(std::mem::take(cur));
        }
    };
    for c in text.nfkd().filter_map(fold).flat_map(char::to_lowercase) {
        if !c.is_alphanumeric() {
            flush(&mut cur, &mut out);
            continue;
        }
        let digit = c.is_ascii_digit();
        if !cur.is_empty() && digit != cur_digit {
            flush(&mut cur, &mut out);
        }
        cur_digit = digit;
        cur.push(c);
    }
    flush(&mut cur, &mut out);
    out
}

/// The canonical form of a word with common spellings (`street` → `st`), if it has one.
pub fn canonical(word: &str) -> Option<&'static str> {
    Some(match word {
        "street" | "st" | "str" | "gali" | "galli" => "st",
        "road" | "rd" => "rd",
        "avenue" | "ave" | "av" => "ave",
        "sector" | "sec" | "sect" => "sec",
        "block" | "blk" | "blok" => "blk",
        "phase" | "ph" | "phs" => "ph",
        "hospital" | "hosp" | "hsp" => "hosp",
        "university" | "univ" | "uni" => "univ",
        "mosque" | "masjid" | "musjid" | "masjad" => "masjid",
        "bazaar" | "bazar" | "baazar" => "bazar",
        "chowk" | "chok" | "chouk" => "chowk",
        "mohalla" | "mohallah" | "muhalla" | "muhallah" | "mohala" => "mohalla",
        "market" | "mkt" | "markaz" => "mkt",
        "station" | "stn" => "stn",
        "society" | "soc" => "soc",
        "international" | "intl" => "intl",
        "national" | "natl" => "natl",
        "number" | "no" | "num" => "no",
        "house" | "hno" => "house",
        "plaza" | "plz" => "plaza",
        "colony" | "col" => "colony",
        "school" | "sch" => "school",
        "college" | "coll" => "college",
        "hotel" | "htl" => "hotel",
        _ => return None,
    })
}

/// The words of `text`, each followed by its canonical form when that differs.
pub fn indexed_tokens(text: &str) -> Vec<String> {
    let mut out = Vec::new();
    for t in tokens(text) {
        let canon = canonical(&t).filter(|c| *c != t);
        out.push(t);
        if let Some(c) = canon {
            out.push(c.to_owned());
        }
    }
    out
}

/// The leading parts of a word worth matching while it's being typed.
pub fn prefixes(word: &str) -> impl Iterator<Item = String> + '_ {
    let chars: Vec<(usize, char)> = word.char_indices().collect();
    let n = chars.len();
    (MIN_PREFIX..n.min(MAX_PREFIX + 1)).map(move |k| word[..chars[k].0].to_owned())
}

/// The typo distance a word allows: none when short, one in a medium word, two in a long one.
pub fn typo_distance(word: &str) -> u8 {
    match word.chars().count() {
        0..=3 => 0,
        4..=7 => 1,
        _ => 2,
    }
}

/// The consonant skeleton of `text` (one key for the whole of it), shared by its Latin and
/// Urdu spellings: vowels, `h`, `w`, `y` and their Urdu counterparts (ا و ی ہ ھ ع) are
/// dropped, and letters that sound alike merge (`q`/`k`/ک, `z`/ز/ذ/ض/ظ, `s`/س/ص/ث, …).
/// Digits stay, so a sector's key still says which one.
pub fn sound(text: &str) -> String {
    let chars: Vec<char> = tokens(text).join("").chars().collect();
    let mut out = String::new();
    let mut i = 0;
    while i < chars.len() {
        let c = chars[i];
        let next = chars.get(i + 1).copied();
        let (key, used): (Option<char>, usize) = match (c, next) {
            ('k', Some('h')) => (Some('K'), 2),
            ('g', Some('h')) => (Some('G'), 2),
            ('s', Some('h')) => (Some('S'), 2),
            ('c', Some('h')) => (Some('C'), 2),
            ('z', Some('h')) => (Some('z'), 2),
            ('p', Some('h')) => (Some('f'), 2),
            ('t' | 'd' | 'b' | 'j' | 'r', Some('h')) => (Some(c), 2),
            ('c', Some('k')) => (Some('k'), 2),
            ('q' | 'c' | 'k', _) => (Some('k'), 1),
            ('x', _) => (Some('k'), 1),
            ('a' | 'e' | 'i' | 'o' | 'u' | 'h' | 'w' | 'y' | 'v', _) => (None, 1),
            ('b' | 'd' | 'f' | 'g' | 'j' | 'l' | 'm' | 'n' | 'p' | 'r' | 's' | 't' | 'z', _) => {
                (Some(c), 1)
            }
            // Urdu (and the Arabic letters it shares). The aspirates written with ھ sound as
            // their Latin spellings do: کھ as kh, گھ as gh, پھ as ph.
            ('ک', Some('ھ')) => (Some('K'), 2),
            ('گ', Some('ھ')) => (Some('G'), 2),
            ('پ', Some('ھ')) => (Some('f'), 2),
            ('ا' | 'و' | 'ی' | 'ے' | 'ہ' | 'ھ' | 'ح' | 'ع' | 'ء' | 'ئ', _) => (None, 1),
            ('ب', _) => (Some('b'), 1),
            ('پ', _) => (Some('p'), 1),
            ('ت' | 'ط' | 'ٹ', _) => (Some('t'), 1),
            ('ث' | 'س' | 'ص', _) => (Some('s'), 1),
            ('ج', _) => (Some('j'), 1),
            ('چ', _) => (Some('C'), 1),
            ('خ', _) => (Some('K'), 1),
            ('د' | 'ڈ', _) => (Some('d'), 1),
            ('ذ' | 'ز' | 'ض' | 'ظ' | 'ژ', _) => (Some('z'), 1),
            ('ر' | 'ڑ', _) => (Some('r'), 1),
            ('ش', _) => (Some('S'), 1),
            ('غ', _) => (Some('G'), 1),
            ('ف', _) => (Some('f'), 1),
            ('ق' | 'ک', _) => (Some('k'), 1),
            ('گ', _) => (Some('g'), 1),
            ('ل', _) => (Some('l'), 1),
            ('م', _) => (Some('m'), 1),
            ('ن' | 'ں', _) => (Some('n'), 1),
            (d, _) if d.is_ascii_digit() => (Some(d), 1),
            _ => (None, 1),
        };
        if let Some(k) = key
            && !out.ends_with(k)
        {
            out.push(k);
        }
        i += used;
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sectors_read_the_same_however_typed() {
        for s in ["G-9/4", "g9 4", "G 9-4", "g-9-4"] {
            assert_eq!(tokens(s), ["g", "9", "4"], "{s}");
        }
        assert_eq!(tokens("DHA Phase-5"), ["dha", "phase", "5"]);
    }

    #[test]
    fn urdu_is_folded() {
        // Arabic yeh and kaf, a diacritic, Urdu digits.
        assert_eq!(tokens("كراچي"), tokens("کراچی"));
        assert_eq!(tokens("مُلتان"), tokens("ملتان"));
        assert_eq!(tokens("سیکٹر ۹"), ["سیکٹر", "9"]);
        assert_eq!(tokens("Café"), ["cafe"]);
    }

    #[test]
    fn latin_and_urdu_sound_alike() {
        for (latin, urdu) in [
            ("Lahore", "لاہور"),
            ("Islamabad", "اسلام آباد"),
            ("Karachi", "کراچی"),
            ("Peshawar", "پشاور"),
            ("Multan", "ملتان"),
            ("Faisalabad", "فیصل آباد"),
            ("Rawalpindi", "راولپنڈی"),
            ("Gujranwala", "گوجرانوالہ"),
            ("Quetta", "کوئٹہ"),
        ] {
            assert_eq!(sound(latin), sound(urdu), "{latin} / {urdu}");
        }
        assert_ne!(sound("Lahore"), sound("Karachi"));
    }

    #[test]
    fn synonyms_and_prefixes() {
        assert_eq!(indexed_tokens("Jinnah Avenue"), ["jinnah", "avenue", "ave"]);
        assert_eq!(canonical("st"), Some("st"));
        assert_eq!(
            prefixes("jinnah").collect::<Vec<_>>(),
            ["ji", "jin", "jinn", "jinna"]
        );
        assert_eq!(prefixes("g").count(), 0);
        assert_eq!(typo_distance("abc"), 0);
        assert_eq!(typo_distance("jinnah"), 1);
        assert_eq!(typo_distance("rawalpindi"), 2);
    }
}
