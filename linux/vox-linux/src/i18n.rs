//! The person's language on Linux (ARCHITECTURE.md, "Translations"): the catalogs `po/i18n.py mo` compiles, read
//! here without the C library's gettext, and handed to the core as its [`Translator`], so the window, the top bar's
//! menu and the core's texts are looked up in one place. The language is chosen by gettext's own rules.
//!
//! Adapted from Verso's `verso_linux::i18n` (THIRD-PARTY-NOTICES.md).

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::OnceLock;
use vox_core::i18n::Translator;

/// The catalogs' name, `<locale directory>/<language>/LC_MESSAGES/vox-nubis.mo`.
pub const DOMAIN: &str = "vox-nubis";

/// A language's translations: each text's forms by its key (the English, or its context and the English joined by
/// U+0004, as gettext joins them), and the rule that picks a plural's form.
#[derive(Default)]
struct Catalog {
    texts: HashMap<String, Vec<String>>,
    plural: Option<Plural>,
    /// The language it is, as its folder is named (`da`, `pt`).
    language: Option<String>,
}

fn catalog() -> &'static Catalog {
    static CATALOG: OnceLock<Catalog> = OnceLock::new();
    CATALOG.get_or_init(|| {
        let Some(directory) = locale_directory() else { return Catalog::default() };
        languages(&|name| std::env::var(name).ok())
            .into_iter()
            .find_map(|language| {
                let bytes = std::fs::read(directory.join(&language).join("LC_MESSAGES").join(format!("{DOMAIN}.mo"))).ok()?;
                Some(Catalog { language: Some(language), ..read_mo(&bytes) })
            })
            .unwrap_or_default()
    })
}

/// Look the core's and the window's texts up in the person's language from now on (`vox_core::i18n`). Called first
/// thing as the window starts.
pub fn install() {
    vox_core::i18n::set_translator(Translator { text: translation, plural: plural_translation });
}

/// The language the texts are in, as its catalog is named (`da`, `zh_CN`); `None` for English, which has no catalog.
pub fn language() -> Option<&'static str> {
    catalog().language.as_deref()
}

/// A text's translation by its key, where the catalog has one.
fn translation(key: &str) -> Option<&'static str> {
    catalog().texts.get(key).and_then(|forms| forms.first()).map(String::as_str)
}

/// A plural's translation, by its English singular, in the form the language's rule gives `count`.
fn plural_translation(one: &str, count: u64) -> Option<&'static str> {
    let catalog = catalog();
    let forms = catalog.texts.get(one).filter(|forms| forms.len() > 1)?;
    let plural = catalog.plural.as_ref()?;
    forms.get(plural.form(count)).or(forms.last()).map(String::as_str)
}

/// Where the catalogs are: `share/locale` beside the install's programs, in `../share/locale` from the program's
/// folder (the tarball's `libexec/vox-nubis` and `share/locale`, a Flatpak's `/app/bin` and `/app/share/locale`), or,
/// run from a checkout, the tree's `target/locale`, which `po/i18n.py mo target/locale` writes.
pub fn locale_directory() -> Option<PathBuf> {
    let installed = std::env::current_exe().ok().and_then(|program| Some(program.parent()?.join("../share/locale")));
    let checkout = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../target/locale");
    installed.into_iter().chain([checkout]).find(|candidate| candidate.is_dir())
}

/// The catalogs to try, most wanted first, by gettext's rules: `LANGUAGE`'s list, unless the locale is C, then the
/// first of `LC_ALL`, `LC_MESSAGES` and `LANG` that is set. Each as `da_DK`, then `da`.
pub(crate) fn languages(variable: &dyn Fn(&str) -> Option<String>) -> Vec<String> {
    let locale = ["LC_ALL", "LC_MESSAGES", "LANG"].iter().find_map(|name| variable(name).filter(|value| !value.is_empty()));
    let Some(locale) = locale else { return Vec::new() };
    if locale == "C" || locale == "POSIX" || locale.starts_with("C.") {
        return Vec::new();
    }
    let wanted = variable("LANGUAGE").filter(|value| !value.is_empty()).unwrap_or_else(|| locale.clone());
    let mut out = Vec::new();
    for entry in wanted.split(':') {
        let name = entry.split(['.', '@']).next().unwrap_or_default();
        if name.is_empty() {
            continue;
        }
        for candidate in [Some(name), name.split('_').next()].into_iter().flatten() {
            if !out.iter().any(|known: &String| known == candidate) {
                out.push(candidate.to_owned());
            }
        }
    }
    out
}

/// The translations of a GNU `.mo` file, and its plural rule; empty when it is not one.
fn read_mo(bytes: &[u8]) -> Catalog {
    let word = |at: usize, big_endian: bool| -> Option<usize> {
        let field: [u8; 4] = bytes.get(at..at + 4)?.try_into().ok()?;
        Some(if big_endian { u32::from_be_bytes(field) } else { u32::from_le_bytes(field) } as usize)
    };
    let big_endian = match word(0, false) {
        Some(0x950412de) => false,
        Some(0xde120495) => true,
        _ => return Catalog::default(),
    };
    let text = |table: usize, index: usize| -> Option<String> {
        let length = word(table + 8 * index, big_endian)?;
        let offset = word(table + 8 * index + 4, big_endian)?;
        String::from_utf8(bytes.get(offset..offset + length)?.to_vec()).ok()
    };
    let (Some(count), Some(originals), Some(translations)) =
        (word(8, big_endian), word(12, big_endian), word(16, big_endian))
    else {
        return Catalog::default();
    };
    let mut catalog = Catalog::default();
    for index in 0..count {
        let (Some(original), Some(translated)) = (text(originals, index), text(translations, index)) else { continue };
        if original.is_empty() {
            // The header: its plural rule, as `Plural-Forms: nplurals=2; plural=(n != 1);`.
            catalog.plural = translated
                .lines()
                .find_map(|line| line.strip_prefix("Plural-Forms:"))
                .and_then(|rule| rule.split("plural=").nth(1))
                .and_then(|expression| Plural::parse(expression.trim().trim_end_matches(';')));
            continue;
        }
        // A plural's original is its English singular and plural, apart by a zero byte, and its translation every
        // form so; the singular is the key.
        let key = original.split('\0').next().unwrap_or_default().to_owned();
        catalog.texts.insert(key, translated.split('\0').map(str::to_owned).collect());
    }
    catalog
}

/// A plural rule as gettext writes it (`n%10==1 && n%100!=11 ? 0 : 1`), parsed once: C's operators on whole numbers.
#[derive(Debug, Clone, PartialEq)]
enum Plural {
    Count,
    Number(u64),
    Not(Box<Plural>),
    Binary(Box<Plural>, Operator, Box<Plural>),
    Choice(Box<Plural>, Box<Plural>, Box<Plural>),
}

#[derive(Debug, Clone, Copy, PartialEq)]
enum Operator {
    Or,
    And,
    Equal,
    NotEqual,
    Less,
    LessOrEqual,
    Greater,
    GreaterOrEqual,
    Plus,
    Minus,
    Times,
    Divided,
    Remainder,
}

impl Plural {
    /// The form for `count`.
    fn form(&self, count: u64) -> usize {
        self.value(count) as usize
    }

    fn value(&self, count: u64) -> u64 {
        match self {
            Plural::Count => count,
            Plural::Number(number) => *number,
            Plural::Not(inner) => u64::from(inner.value(count) == 0),
            Plural::Choice(test, yes, no) => if test.value(count) != 0 { yes.value(count) } else { no.value(count) },
            Plural::Binary(left, operator, right) => {
                let (left, right) = (left.value(count), right.value(count));
                match operator {
                    Operator::Or => u64::from(left != 0 || right != 0),
                    Operator::And => u64::from(left != 0 && right != 0),
                    Operator::Equal => u64::from(left == right),
                    Operator::NotEqual => u64::from(left != right),
                    Operator::Less => u64::from(left < right),
                    Operator::LessOrEqual => u64::from(left <= right),
                    Operator::Greater => u64::from(left > right),
                    Operator::GreaterOrEqual => u64::from(left >= right),
                    Operator::Plus => left.wrapping_add(right),
                    Operator::Minus => left.wrapping_sub(right),
                    Operator::Times => left.wrapping_mul(right),
                    Operator::Divided => left.checked_div(right).unwrap_or(0),
                    Operator::Remainder => left.checked_rem(right).unwrap_or(0),
                }
            }
        }
    }

    fn parse(expression: &str) -> Option<Plural> {
        let tokens = tokens(expression)?;
        let mut position = 0;
        let rule = choice(&tokens, &mut position)?;
        (position == tokens.len()).then_some(rule)
    }
}

#[derive(Debug, Clone, PartialEq)]
enum Token {
    Count,
    Number(u64),
    Symbol(&'static str),
}

fn tokens(expression: &str) -> Option<Vec<Token>> {
    const SYMBOLS: [&str; 18] =
        ["||", "&&", "==", "!=", "<=", ">=", "<", ">", "+", "-", "*", "/", "%", "!", "?", ":", "(", ")"];
    let mut out = Vec::new();
    let mut rest = expression;
    while let Some(first) = rest.chars().next() {
        if first.is_whitespace() {
            rest = &rest[first.len_utf8()..];
        } else if first == 'n' {
            out.push(Token::Count);
            rest = &rest[1..];
        } else if first.is_ascii_digit() {
            let digits = rest.find(|character: char| !character.is_ascii_digit()).unwrap_or(rest.len());
            out.push(Token::Number(rest[..digits].parse().ok()?));
            rest = &rest[digits..];
        } else {
            let symbol = SYMBOLS.iter().find(|symbol| rest.starts_with(**symbol))?;
            out.push(Token::Symbol(symbol));
            rest = &rest[symbol.len()..];
        }
    }
    Some(out)
}

/// `test ? yes : no`, the loosest, and right to left.
fn choice(tokens: &[Token], position: &mut usize) -> Option<Plural> {
    let test = binary(tokens, position, 0)?;
    if tokens.get(*position) != Some(&Token::Symbol("?")) {
        return Some(test);
    }
    *position += 1;
    let yes = choice(tokens, position)?;
    if tokens.get(*position) != Some(&Token::Symbol(":")) {
        return None;
    }
    *position += 1;
    let no = choice(tokens, position)?;
    Some(Plural::Choice(Box::new(test), Box::new(yes), Box::new(no)))
}

/// C's binary operators, loosest first.
const LEVELS: [&[(&str, Operator)]; 6] = [
    &[("||", Operator::Or)],
    &[("&&", Operator::And)],
    &[("==", Operator::Equal), ("!=", Operator::NotEqual)],
    &[("<=", Operator::LessOrEqual), (">=", Operator::GreaterOrEqual), ("<", Operator::Less), (">", Operator::Greater)],
    &[("+", Operator::Plus), ("-", Operator::Minus)],
    &[("*", Operator::Times), ("/", Operator::Divided), ("%", Operator::Remainder)],
];

fn binary(tokens: &[Token], position: &mut usize, level: usize) -> Option<Plural> {
    let Some(operators) = LEVELS.get(level) else { return unary(tokens, position) };
    let mut left = binary(tokens, position, level + 1)?;
    while let Some(Token::Symbol(symbol)) = tokens.get(*position) {
        let Some((_, operator)) = operators.iter().find(|(name, _)| name == symbol) else { break };
        *position += 1;
        let right = binary(tokens, position, level + 1)?;
        left = Plural::Binary(Box::new(left), *operator, Box::new(right));
    }
    Some(left)
}

fn unary(tokens: &[Token], position: &mut usize) -> Option<Plural> {
    let token = tokens.get(*position)?.clone();
    *position += 1;
    match token {
        Token::Count => Some(Plural::Count),
        Token::Number(number) => Some(Plural::Number(number)),
        Token::Symbol("!") => Some(Plural::Not(Box::new(unary(tokens, position)?))),
        Token::Symbol("(") => {
            let inner = choice(tokens, position)?;
            (tokens.get(*position) == Some(&Token::Symbol(")"))).then(|| *position += 1)?;
            Some(inner)
        }
        Token::Symbol(_) => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn environment(pairs: &[(&str, &str)]) -> impl Fn(&str) -> Option<String> {
        let pairs: Vec<(String, String)> = pairs.iter().map(|(name, value)| (name.to_string(), value.to_string())).collect();
        move |name| pairs.iter().find(|(known, _)| known == name).map(|(_, value)| value.clone())
    }

    #[test]
    fn languages_follow_gettexts_rules() {
        assert_eq!(languages(&environment(&[("LANG", "da_DK.UTF-8")])), ["da_DK", "da"]);
        assert_eq!(languages(&environment(&[("LANG", "en_US.UTF-8"), ("LC_ALL", "de_DE.UTF-8")])), ["de_DE", "de"]);
        assert_eq!(languages(&environment(&[("LANG", "da_DK.UTF-8"), ("LANGUAGE", "pt_BR:fr")])), ["pt_BR", "pt", "fr"]);
        assert_eq!(languages(&environment(&[("LANG", "sr_RS@latin")])), ["sr_RS", "sr"]);
        // LANGUAGE is ignored under the C locale, as gettext ignores it.
        assert!(languages(&environment(&[("LANG", "C.UTF-8"), ("LANGUAGE", "da")])).is_empty());
        assert!(languages(&environment(&[])).is_empty());
    }

    #[test]
    fn reads_the_catalogs_the_tool_compiles() {
        let directory = tempfile::tempdir().expect("a temporary directory");
        let catalog = directory.path().join("da.po");
        std::fs::write(&catalog, "msgid \"\"\nmsgstr \"Content-Type: text/plain; charset=UTF-8\\n\"\n\nmsgid \"Sign In\"\nmsgstr \"Log ind\"\n\nmsgid \"Back\"\nmsgstr \"\"\n")
            .expect("the catalog is written");
        let compiled = compile(directory.path(), &catalog, "da");
        let translations = read_mo(&std::fs::read(compiled).expect("the tool compiled it")).texts;
        assert_eq!(translations.get("Sign In").map(|forms| forms[0].as_str()), Some("Log ind"));
        assert_eq!(translations.len(), 1, "untranslated texts and the header are left out: {translations:?}");
        assert!(read_mo(b"not a catalog").texts.is_empty());
    }

    #[test]
    fn reads_plurals_and_contexts_by_the_languages_rule() {
        let directory = tempfile::tempdir().expect("a temporary directory");
        let catalog = directory.path().join("ru.po");
        std::fs::write(
            &catalog,
            "msgid \"\"\nmsgstr \"Content-Type: text/plain; charset=UTF-8\\n\"\n\n\
             msgid \"{count} photo\"\nmsgid_plural \"{count} photos\"\n\
             msgstr[0] \"{count} фотография\"\nmsgstr[1] \"{count} фотографии\"\nmsgstr[2] \"{count} фотографий\"\n\n\
             msgctxt \"verb\"\nmsgid \"Archive\"\nmsgstr \"Архивировать\"\n",
        )
        .expect("the catalog is written");
        let compiled = read_mo(&std::fs::read(compile(directory.path(), &catalog, "ru")).expect("the tool compiled it"));
        let plural = compiled.plural.clone().expect("the header's plural rule is read");
        let forms = &compiled.texts["{count} photo"];
        let form = |count: u64| forms[plural.form(count)].as_str();
        assert_eq!(form(1), "{count} фотография");
        assert_eq!(form(3), "{count} фотографии");
        assert_eq!(form(5), "{count} фотографий");
        assert_eq!(form(11), "{count} фотографий");
        assert_eq!(form(21), "{count} фотография");
        assert_eq!(form(22), "{count} фотографии");
        assert_eq!(compiled.texts["verb\u{4}Archive"], ["Архивировать"]);
    }

    #[test]
    fn plural_rules_follow_c() {
        let arabic = Plural::parse("(n==0 ? 0 : n==1 ? 1 : n==2 ? 2 : n%100>=3 && n%100<=10 ? 3 : n%100>=11 ? 4 : 5)")
            .expect("Arabic's rule parses");
        let forms: Vec<usize> = [0, 1, 2, 3, 10, 11, 99, 100, 102, 103].iter().map(|count| arabic.form(*count)).collect();
        assert_eq!(forms, [0, 1, 2, 3, 3, 4, 4, 5, 5, 3]);
        let french = Plural::parse("(n > 1)").expect("French's rule parses");
        assert_eq!([0, 1, 2].map(|count| french.form(count)), [0, 0, 1]);
        assert_eq!(Plural::parse("0").map(|rule| rule.form(7)), Some(0));
        assert_eq!(Plural::parse("!n").map(|rule| rule.form(0)), Some(1));
        assert!(Plural::parse("n ==").is_none());
        assert!(Plural::parse("(n != 1").is_none());
    }

    /// Compile one catalog with `po/i18n.py`'s own compiler, by loading the tool as a module.
    fn compile(directory: &Path, catalog: &Path, language: &str) -> PathBuf {
        let tool = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../po/i18n.py");
        let script = "import importlib.util, sys\nfrom pathlib import Path\nspec = importlib.util.spec_from_file_location('i18n', sys.argv[1])\ntool = importlib.util.module_from_spec(spec)\nspec.loader.exec_module(tool)\ntool.LANGUAGES = {sys.argv[4]: sys.argv[4]}\ntool.PLURALS.setdefault('ru', ('nplurals=3; plural=(n%10==1 && n%100!=11 ? 0 : n%10>=2 && n%10<=4 && (n%100<12 || n%100>14) ? 1 : 2);', ['one', 'few', 'many']))\ntool.PO = Path(sys.argv[2]).parent\ntool.extract = lambda: ({}, [])\ntool.command_mo(sys.argv[3])\n";
        let status = std::process::Command::new("python3")
            .args(["-c", script])
            .arg(&tool)
            .arg(catalog)
            .arg(directory.join("locale"))
            .arg(language)
            .status()
            .expect("python3 runs");
        assert!(status.success());
        directory.join("locale").join(language).join("LC_MESSAGES").join(format!("{DOMAIN}.mo"))
    }
}
