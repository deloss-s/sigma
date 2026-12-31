//! Fonts that Sigma gets from the Google Fonts collection. They lie next to the settings, one folder for each family.
//!
//! Nothing here touches the network unless someone asks for a font.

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

/// Loads a family and returns its exact name. Takes a while: not for the thread of the window.
pub fn install(family: &str) -> Result<String, String> {
    let key: String = family.chars().filter(char::is_ascii_alphanumeric).map(|c| c.to_ascii_lowercase()).collect();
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
    let agent: ureq::Agent = ureq::Agent::config_builder().timeout_connect(Some(Duration::from_secs(15))).timeout_global(Some(Duration::from_secs(180))).build().into();
    // Names of variable fonts have brackets.
    let url = format!("{SOURCE}/{}", path.replace('[', "%5B").replace(']', "%5D").replace(',', "%2C"));
    match agent.get(&url).call() {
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
}
