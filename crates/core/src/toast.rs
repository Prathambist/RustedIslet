//! What a notification says, from the XML Windows keeps of it. Anything on this PC can send one,
//! and web pages through a browser, so none of it is trusted.
//! https://learn.microsoft.com/en-us/windows/apps/develop/notifications/app-notifications/adaptive-interactive-toasts

#[derive(Debug, Default, PartialEq)]
pub struct Toast {
    /// In the order they're written, but the attribution last, where `app_of` looks for a site.
    pub texts: Vec<String>,
    pub face: Option<Face>,
}

/// Whoever sent it. `file` is as the sender wrote it, for `local_file`.
#[derive(Debug, PartialEq)]
pub struct Face {
    pub file: String,
    pub round: bool,
}

#[derive(Default)]
struct Binding {
    generic: bool,
    texts: Vec<String>,
    attribution: Vec<String>,
    face: Option<Face>,
}

/// `values` fill in texts that are only `{name}`. Never fails: what it can't follow is left out.
pub fn read(xml: &str, values: &[(String, String)]) -> Toast {
    let filled = |text: &str| {
        let name = text.strip_prefix('{').and_then(|t| t.strip_suffix('}'));
        let value = name.and_then(|name| values.iter().find(|v| v.0 == name));
        value.map_or(text, |v| v.1.as_str()).trim().chars().take(400).collect::<String>()
    };
    let mut bindings: Vec<Binding> = vec![];
    let (mut visual, mut inside) = (false, false);
    // The one being read, and whether it's the attribution.
    let mut text: Option<(bool, String)> = None;
    let mut rest = xml;
    while !rest.is_empty() {
        let (before, tail) = rest.split_at(rest.find('<').unwrap_or(rest.len()));
        if let Some((_, said)) = &mut text {
            decode(before, said);
        }
        if let Some(comment) = tail.strip_prefix("<!--") {
            rest = comment.split_once("-->").map_or("", |c| c.1);
            continue;
        }
        if let Some(data) = tail.strip_prefix("<![CDATA[") {
            let (data, next) = data.split_once("]]>").unwrap_or((data, ""));
            if let Some((_, said)) = &mut text {
                said.push_str(data);
            }
            rest = next;
            continue;
        }
        let Some(end) = tag_end(tail) else { break };
        rest = &tail[end + 1..];
        let tag = &tail[1..end];
        let (closes, tag) = tag.strip_prefix('/').map_or((false, tag), |t| (true, t));
        let (empty, tag) = tag.strip_suffix('/').map_or((false, tag), |t| (true, t));
        let (name, attributes) = tag.split_at(tag.find(char::is_whitespace).unwrap_or(tag.len()));
        let opens = !closes && !empty;
        match name {
            "visual" => (visual, inside) = (opens, false),
            "binding" if visual => {
                inside = opens;
                if !closes {
                    let generic = attribute(attributes, "template").is_some_and(|t| t.eq_ignore_ascii_case("ToastGeneric"));
                    bindings.push(Binding { generic, ..Binding::default() });
                }
            }
            "text" if inside && opens => {
                let placed = attribute(attributes, "placement").is_some_and(|p| p.eq_ignore_ascii_case("attribution"));
                text = Some((placed, String::new()));
            }
            "text" => {
                if let (Some((placed, said)), Some(binding)) = (text.take(), bindings.last_mut()) {
                    let said = filled(said.trim());
                    let list = if placed { &mut binding.attribution } else { &mut binding.texts };
                    if !said.is_empty() && list.len() < 8 {
                        list.push(said);
                    }
                }
            }
            "image" if inside && !closes => {
                let is = |name, value: &str| attribute(attributes, name).is_some_and(|a| a.eq_ignore_ascii_case(value));
                if let (Some(binding), true) = (bindings.last_mut(), is("placement", "appLogoOverride")) {
                    let file = filled(attribute(attributes, "src").unwrap_or_default().trim());
                    if !file.is_empty() && binding.face.is_none() {
                        binding.face = Some(Face { file, round: is("hint-crop", "circle") });
                    }
                }
            }
            _ => {}
        }
    }
    let at = bindings.iter().position(|b| b.generic).unwrap_or(0);
    let Some(mut binding) = (at < bindings.len()).then(|| bindings.swap_remove(at)) else { return Toast::default() };
    binding.texts.append(&mut binding.attribution);
    Toast { texts: binding.texts, face: binding.face }
}

/// Where the tag at the start ends. A `>` between quotes doesn't count.
fn tag_end(tag: &str) -> Option<usize> {
    let mut quote = None;
    tag.bytes().position(|byte| {
        match quote {
            Some(open) if byte == open => quote = None,
            None if byte == b'"' || byte == b'\'' => quote = Some(byte),
            None => return byte == b'>',
            _ => {}
        }
        false
    })
}

fn attribute(mut rest: &str, wanted: &str) -> Option<String> {
    loop {
        let (name, after) = rest.split_once('=')?;
        let after = after.trim_start();
        let quote = after.chars().next().filter(|&c| c == '"' || c == '\'')?;
        let (value, next) = after[1..].split_once(quote)?;
        if name.trim() == wanted {
            let mut decoded = String::new();
            decode(value, &mut decoded);
            return Some(decoded);
        }
        rest = next;
    }
}

/// Adds the text with its `&...;` read. One it doesn't know stays as it is.
fn decode(mut text: &str, to: &mut String) {
    while let Some(at) = text.find('&') {
        to.push_str(&text[..at]);
        text = &text[at + 1..];
        let known = text.split_once(';').and_then(|(name, next)| {
            let letter = match name {
                "amp" => '&',
                "lt" => '<',
                "gt" => '>',
                "quot" => '"',
                "apos" => '\'',
                _ => {
                    let number = name.strip_prefix('#')?;
                    let code = match number.strip_prefix('x') {
                        Some(hex) => u32::from_str_radix(hex, 16),
                        None => number.parse(),
                    };
                    char::from_u32(code.ok()?)?
                }
            };
            Some((letter, next))
        });
        let (letter, next) = known.unwrap_or(('&', text));
        to.push(letter);
        text = next;
    }
    to.push_str(text);
}

/// The file on this PC that a picture's `src` names. Nothing on the network, as opening that would
/// send the PC's sign-in to a stranger. `local` is the `%LocalAppData%` folder.
pub fn local_file(src: &str, app_id: &str, local: &str) -> Option<String> {
    let starts = |prefix: &str| src.get(..prefix.len()).is_some_and(|s| s.eq_ignore_ascii_case(prefix)).then(|| &src[prefix.len()..]);
    let path = if let Some(file) = starts("file:///") {
        unescape(file)?
    } else if let Some(data) = starts("ms-appdata:///") {
        let (kind, rest) = data.split_once('/')?;
        let state = [("local", "LocalState"), ("roaming", "RoamingState"), ("temp", "TempState")];
        let state = state.iter().find(|s| kind.eq_ignore_ascii_case(s.0))?.1;
        // Only apps from the Store have such a folder: "Family_hash!App".
        let family = app_id.split_once('!')?.0;
        if !family.contains('_') || family.contains(['\\', '/', ':']) || family.contains("..") {
            return None;
        }
        format!("{local}\\Packages\\{family}\\{state}\\{}", unescape(rest)?)
    } else {
        src.to_string()
    };
    // Only from a drive letter, which leaves out `\\server` and `\\?\` as well.
    let path = path.replace('/', "\\");
    let mut start = path.bytes();
    let drive = start.next().is_some_and(|b| b.is_ascii_alphabetic()) && start.next() == Some(b':') && start.next() == Some(b'\\');
    // A second colon would be another of the file's streams.
    let odd = |part: &str| part == ".." || part.contains([':', '\0']);
    (drive && !path[3..].split('\\').any(odd)).then_some(path)
}

/// Reads `%XX` in an address.
fn unescape(address: &str) -> Option<String> {
    let mut parts = address.split('%');
    let mut bytes = parts.next().unwrap_or_default().as_bytes().to_vec();
    for part in parts {
        let code = part.get(..2).filter(|c| c.bytes().all(|b| b.is_ascii_hexdigit()));
        bytes.push(u8::from_str_radix(code?, 16).ok()?);
        bytes.extend_from_slice(&part.as_bytes()[2..]);
    }
    String::from_utf8(bytes).ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    const SAMPLE: &str = r#"<?xml version="1.0"?><toast launch="a>b"><visual>
        <binding template='ToastImageAndText01'><text>old</text></binding>
        <binding template="ToastGeneric">
          <text placement="attribution">web.whatsapp.com</text>
          <!-- <text>not this</text> -->
          <text hint-maxLines="1">Asha &amp; Ré &#x1F600;&#33; &nope; &</text>
          <text><![CDATA[1 < 2 &amp;]]></text>
          <text>{body}</text><text/><text>  </text>
          <image placement='AppLogoOverride' hint-crop="Circle" src="file:///C:/a%20b/&apos;.png"/>
          <image src="C:\hero.png"/>
        </binding></visual>
        <actions><text>Reply</text></actions><text>after</text></toast>"#;

    fn values() -> Vec<(String, String)> {
        vec![("body".into(), "hi".into())]
    }

    #[test]
    fn reads_who_wrote_what_and_their_face() {
        let toast = read(SAMPLE, &values());
        assert_eq!(toast.texts, ["Asha & Ré 😀! &nope; &", "1 < 2 &amp;", "hi", "web.whatsapp.com"]);
        assert_eq!(toast.face, Some(Face { file: "file:///C:/a%20b/'.png".into(), round: true }));
        let first = read("<toast><visual><binding template='x'><text>a</text></binding><binding><text>b</text></binding></visual></toast>", &[]);
        assert_eq!(first, Toast { texts: vec!["a".into()], face: None });
        assert_eq!(read("<toast><visual><binding><text>{lol}</text></binding></visual></toast>", &[]).texts, ["{lol}"]);
    }

    #[test]
    fn rubbish_is_no_trouble() {
        for (at, _) in SAMPLE.char_indices() {
            read(&SAMPLE[..at], &values());
            read(&SAMPLE[at..], &values());
        }
        for rubbish in ["", "<", "<>", "</>", "<visual><binding <text", "<a b=>", "&#xFFFFFFFF;", "<![CDATA["] {
            assert_eq!(read(rubbish, &[]), Toast::default(), "{rubbish}");
        }
    }

    #[test]
    fn only_files_on_this_pc_are_opened() {
        let file = |src| local_file(src, "Maker.Chat_abc!App", r"C:\L");
        assert_eq!(file("file:///C:/a%20b/%C3%A9.png").as_deref(), Some(r"C:\a b\é.png"));
        assert_eq!(file(r"c:\pictures\100%.png").as_deref(), Some(r"c:\pictures\100%.png"));
        assert_eq!(file("ms-appdata:///Temp/a/b.png").as_deref(), Some(r"C:\L\Packages\Maker.Chat_abc\TempState\a\b.png"));
        for src in [
            r"\\server\share\a.png", "//server/a.png", "file://server/a.png", "file:////server/a.png", "file:///%5C%5Cserver/a.png",
            r"\\?\UNC\server\a.png", "https://example.com/a.png", "ms-appx:///a.png", r"C:\a\..\b.png", "file:///C:/%2E%2E/b.png",
            "ms-appdata:///local/../x", "ms-appdata:///other/x", r"C:\a.png:stream", "file:///C:/%zz", "file:///C:/%+1", "a.png", "",
        ] {
            assert_eq!(file(src), None, "{src}");
        }
        assert_eq!(local_file("ms-appdata:///local/a", "Chrome", r"C:\L"), None);
        assert_eq!(local_file("ms-appdata:///local/a", r"..\x_!App", r"C:\L"), None);
    }
}
