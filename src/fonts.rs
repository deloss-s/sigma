//! Fonts that Sigma gets from the Google Fonts collection. They lie next to the settings, one folder for each family.
//!
//! Nothing here touches the network unless someone looks through the collection or installs a font.

use std::io::Read;
use std::path::PathBuf;
use std::time::Duration;

const SOURCE: &str = "https://raw.githubusercontent.com/google/fonts/main";
/// The collection is sorted by license.
const LICENSES: [&str; 3] = ["ofl", "apache", "ufl"];
/// Some fonts for Chinese or Japanese have more than 20 MB.
const LIMIT: u64 = 80 << 20;

pub fn dir() -> PathBuf {
    crate::io::data_dir().join("Fonts")
}

/// The families that were installed here, by name.
pub fn installed() -> Vec<String> {
    let mut all: Vec<String> = std::fs::read_dir(dir())
        .into_iter()
        .flatten()
        .flatten()
        .filter(|e| e.path().is_dir())
        .filter_map(|e| e.file_name().into_string().ok())
        .filter(|n| !n.starts_with('.'))
        .collect();
    all.sort_by_key(|n| n.to_lowercase());
    all
}

/// The files of all installed families, with the name of the family.
pub fn files() -> Vec<(String, Vec<u8>)> {
    let mut out = vec![];
    for name in installed() {
        let mut paths: Vec<_> = std::fs::read_dir(dir().join(&name)).into_iter().flatten().flatten().map(|e| e.path()).filter(|p| p.to_str().is_some_and(is_font)).collect();
        paths.sort();
        out.extend(paths.iter().filter_map(|p| Some((name.clone(), std::fs::read(p).ok()?))));
    }
    out
}

/// Puts a family into the Trash.
pub fn remove(name: &str) -> Result<(), String> {
    if !installed().iter().any(|n| n == name) {
        return Ok(());
    }
    trash::delete(dir().join(name)).map_err(|e| format!("Cannot remove {name}: {e}"))
}

fn is_font(name: &str) -> bool {
    let n = name.to_lowercase();
    n.ends_with(".ttf") || n.ends_with(".otf")
}

/// The families of the collection with their kind, the most used first. `scripts/catalog.py` writes the list.
pub fn catalog() -> &'static [(&'static str, &'static str)] {
    static ALL: std::sync::OnceLock<Vec<(&'static str, &'static str)>> = std::sync::OnceLock::new();
    ALL.get_or_init(|| include_str!("../assets/fonts.txt").lines().filter_map(|l| l.split_once('\t')).collect())
}

/// Only what counts in a search. Names typed in Russian are read by their sound.
fn plain(s: &str) -> Vec<char> {
    let mut out = vec![];
    for c in s.chars().flat_map(char::to_lowercase) {
        match "абвгдеёжзийклмнопрстуфхцчшщъыьэюя".chars().position(|x| x == c) {
            Some(i) => {
                const SOUNDS: [&str; 33] = [
                    "a", "b", "v", "g", "d", "e", "e", "zh", "z", "i", "i", "k", "l", "m", "n", "o", "p", "r", "s", "t", "u", "f", "h", "c", "ch", "sh", "sh", "", "y", "", "e", "yu", "ya",
                ];
                out.extend(SOUNDS[i].chars());
            }
            None if c.is_alphanumeric() => out.push(c),
            None => {}
        }
    }
    out
}

/// What someone types to find a font: a part of the name, words in any order, a slip here and there.
pub struct Query {
    all: Vec<char>,
    words: Vec<Vec<char>>,
}

impl Query {
    pub fn new(s: &str) -> Self {
        Query { all: plain(s), words: s.split_whitespace().map(plain).filter(|w| !w.is_empty()).collect() }
    }
    pub fn is_empty(&self) -> bool {
        self.all.is_empty()
    }
    /// How far the name is from what was typed, 0 being the closest. `None` if it is something else.
    pub fn rank(&self, name: &str) -> Option<usize> {
        let has = |hay: &[char], w: &[char]| hay.windows(w.len()).any(|x| x == w);
        let n = plain(name);
        if self.is_empty() || n == self.all {
            return Some(0);
        }
        if n.starts_with(&self.all) {
            return Some(1);
        }
        if name.split_whitespace().any(|w| plain(w).starts_with(&self.all)) {
            return Some(2);
        }
        if has(&n, &self.all) {
            return Some(3);
        }
        if self.words.len() > 1 && self.words.iter().all(|w| has(&n, w)) {
            return Some(4);
        }
        let slips = match self.all.len() {
            0..4 => return None,
            4..8 => 1,
            _ => 2,
        };
        let d = distance(&self.all, &n);
        (d <= slips).then_some(4 + d)
    }
}

/// The fewest changes that turn `a` into the start of `b`.
fn distance(a: &[char], b: &[char]) -> usize {
    let b = &b[..b.len().min(a.len() + 2)];
    let mut before: Vec<usize> = vec![];
    let mut row: Vec<usize> = (0..=b.len()).collect();
    for i in 1..=a.len() {
        let mut next = vec![i];
        for j in 1..=b.len() {
            let mut d = (row[j] + 1).min(next[j - 1] + 1).min(row[j - 1] + usize::from(a[i - 1] != b[j - 1]));
            // Two letters in the wrong order are one slip.
            if i > 1 && j > 1 && a[i - 1] == b[j - 2] && a[i - 2] == b[j - 1] {
                d = d.min(before[j - 2] + 1);
            }
            next.push(d);
        }
        before = std::mem::replace(&mut row, next);
    }
    row.into_iter().min().unwrap_or(0)
}

fn key(family: &str) -> String {
    family.chars().filter(char::is_ascii_alphanumeric).map(|c| c.to_ascii_lowercase()).collect()
}

/// A tiny font with only the letters of the name of a family, to show how it looks. Kept on the disk.
/// Takes a while: not for the thread of the window.
pub fn sample(family: &str) -> Option<Vec<u8>> {
    let path = dir().join(".samples").join(format!("{}.ttf", key(family)));
    if let Ok(b) = std::fs::read(&path) {
        return Some(b);
    }
    let bytes = if let Some(d) = std::env::var_os("SIGMA_FONTS") {
        std::fs::read(PathBuf::from(d).join("samples").join(format!("{}.ttf", key(family)))).ok()?
    } else {
        let mut name = String::new();
        for b in family.bytes() {
            if b.is_ascii_alphanumeric() { name.push(b as char) } else { name.push_str(&format!("%{b:02X}")) }
        }
        // Some families have no regular weight. This gives the ones that exist.
        let css = fetch(&format!("https://fonts.googleapis.com/css?family={name}:400,300,700,400i&text={name}")).ok()??;
        let css = String::from_utf8(css).ok()?;
        let faces: Vec<&str> = css.split("@font-face").skip(1).collect();
        let face = faces.iter().min_by_key(|f| (!f.contains("font-style: normal"), !f.contains("font-weight: 400")))?;
        let url = face.split_once("url(")?.1.split_once(')')?.0;
        if !url.starts_with("https://fonts.gstatic.com/") {
            return None;
        }
        fetch(url).ok()??
    };
    skrifa::FontRef::new(&bytes).ok()?;
    let _ = crate::io::write_file(&path, &bytes);
    Some(bytes)
}

/// Loads a family and returns its exact name. Takes a while: not for the thread of the window.
pub fn install(family: &str) -> Result<String, String> {
    let key = key(family);
    let unknown = || format!("{} is not in Google Fonts", family.trim());
    if key.is_empty() {
        return Err(unknown());
    }
    for license in LICENSES {
        let Some(about) = get(&format!("{license}/{key}/METADATA.pb"))? else { continue };
        let (name, files) = read_about(&String::from_utf8_lossy(&about));
        // Letters that are not Latin fall out of the key, so make sure that it is the same family.
        if !name.eq_ignore_ascii_case(family.trim()) || files.is_empty() {
            continue;
        }
        let mut loaded = vec![];
        for f in files {
            let bytes = get(&format!("{license}/{key}/{f}"))?.ok_or_else(|| format!("{name}: {f} is missing in Google Fonts"))?;
            skrifa::FontRef::new(&bytes).map_err(|e| format!("{name}: {f} is not a font ({e})"))?;
            loaded.push((f, bytes));
        }
        // Under another name first, so that half a family never counts as installed.
        let (part, to) = (dir().join(format!(".{key}")), dir().join(&name));
        let _ = std::fs::remove_dir_all(&part);
        for (f, bytes) in loaded {
            crate::io::write_file(&part.join(f), &bytes)?;
        }
        if to.exists() {
            std::fs::remove_dir_all(&to).map_err(|e| format!("Cannot replace {name}: {e}"))?;
        }
        std::fs::rename(&part, &to).map_err(|e| format!("Cannot install {name}: {e}"))?;
        return Ok(name);
    }
    Err(unknown())
}

/// The name of the family and its files. The format is the text form of a protocol buffer.
fn read_about(s: &str) -> (String, Vec<String>) {
    // Only the lines of the family itself start without spaces.
    let value = |l: &str, key: &str| Some(l.strip_prefix(key)?.trim().strip_prefix('"')?.strip_suffix('"')?.to_owned());
    let safe = |f: &String| !f.contains(['/', '\\']) && !f.starts_with('.');
    let name = s.lines().find_map(|l| value(l, "name:")).filter(safe).unwrap_or_default();
    let files = s.lines().filter_map(|l| value(l.trim(), "filename:")).filter(|f| is_font(f) && safe(f)).collect();
    (name, files)
}

/// `None` if there is no such file. `SIGMA_FONTS` names a folder to take instead of the network, which the tests use.
fn get(path: &str) -> Result<Option<Vec<u8>>, String> {
    if let Some(d) = std::env::var_os("SIGMA_FONTS") {
        return Ok(std::fs::read(PathBuf::from(d).join(path)).ok());
    }
    // Names of variable fonts have brackets.
    fetch(&format!("{SOURCE}/{}", path.replace('[', "%5B").replace(']', "%5D").replace(',', "%2C")))
}

fn fetch(url: &str) -> Result<Option<Vec<u8>>, String> {
    static AGENT: std::sync::OnceLock<ureq::Agent> = std::sync::OnceLock::new();
    let agent = AGENT.get_or_init(|| ureq::Agent::config_builder().timeout_connect(Some(Duration::from_secs(15))).timeout_global(Some(Duration::from_secs(180))).build().into());
    match agent.get(url).call() {
        Ok(mut r) => {
            let mut out = vec![];
            r.body_mut().as_reader().take(LIMIT + 1).read_to_end(&mut out).map_err(|e| format!("The font did not load: {e}"))?;
            if out.len() as u64 > LIMIT { Err("The font is too large".into()) } else { Ok(Some(out)) }
        }
        Err(ureq::Error::StatusCode(404)) => Ok(None),
        Err(e) => Err(format!("Cannot reach Google Fonts: {e}")),
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn reads_the_description_of_a_family() {
        let s = "name: \"Two Words\"\nfonts {\n  name: \"Other\"\n  filename: \"A[wght].ttf\"\n}\nfonts {\n  filename: \"../b.ttf\"\n}\nsource {\n  files {\n    source_file: \"x.ttf\"\n  }\n}\n";
        assert_eq!(super::read_about(s), ("Two Words".into(), vec!["A[wght].ttf".into()]));
        assert_eq!(super::read_about("name: \"../x\"").0, "");
    }

    #[test]
    fn a_name_need_not_be_exact() {
        let find = |q: &str| {
            let q = super::Query::new(q);
            let mut hits: Vec<_> = super::catalog().iter().filter_map(|f| Some((q.rank(f.0)?, f.0))).collect();
            hits.sort_by_key(|h| h.0);
            hits.into_iter().map(|h| h.1).take(5).collect::<Vec<_>>()
        };
        assert!(super::catalog().len() > 1900);
        for (typed, wanted) in [
            ("porter", "Porter Sans Block"),
            ("block porter", "Porter Sans Block"),
            ("limlight", "Limelight"),
            ("monotno", "Monoton"),
            ("montserat", "Montserrat"),
            ("playfairdisplay", "Playfair Display"),
            ("mono jet", "JetBrains Mono"),
            ("роб", "Roboto"),
            ("монтсеррат", "Montserrat"),
            ("Roboto", "Roboto"),
        ] {
            assert!(find(typed).contains(&wanted), "{typed}: {:?}", find(typed));
        }
        assert_eq!(find("roboto")[0], "Roboto");
        assert!(find("zzqqxx").is_empty());
    }
}
