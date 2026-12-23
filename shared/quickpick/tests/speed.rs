//! Matching and ranking stay well within a frame (docs/palette.md, "Speed"): 2,000 conversations with their members,
//! plus 300 commands and settings, ranked for each keystroke of a few typical texts. The crate is built optimized
//! even in a debug build (the workspace's `profile.dev.package.quickpick`), as the app's palette runs it.
//!
//! `cargo test -p quickpick --test speed -- --nocapture` prints the numbers.

use quickpick::{Candidate, Entry, Kind, Query, Ranker, Store};
use std::time::{Duration, Instant, UNIX_EPOCH};

const FIRST: &[&str] = &[
    "Anna", "Søren", "Mette", "Jørgen", "Åse", "Lars", "Ærenlund", "Birgitte", "Niels", "Karen", "Jürgen", "Anke", "Günther",
    "Sabine", "Ole", "Pia", "Henrik", "Lærke", "Bjørn", "Frida", "Mads", "Ida", "Kasper", "Signe", "Rasmus",
];
const LAST: &[&str] = &[
    "Berg", "Kierkegaard", "Østergaard", "Møller", "Müller", "Groß", "Holm", "Jensen", "Nielsen", "Hansen", "Pedersen", "Ågård",
    "Schäfer", "Weiß", "Dahl", "Lund", "Krogh", "Skov", "Bæk", "Thomsen",
];
const TOPICS: &[&str] = &[
    "Design review", "Release planning", "Lunch", "Budget", "Aarhus kontoret", "Kaffeklubben", "Projekt Ærø", "Sprint", "Support",
    "Marketing", "Weekly sync", "Bestyrelsen", "Fredagsbar", "Hjemmeside", "Infrastruktur", "Kundeservice", "Onboarding",
];
const VERBS: &[&str] = &["Open", "Show", "Start", "Stop", "Mark", "Copy", "Add", "Set", "Turn", "Leave", "Join", "Find", "Archive"];
const NOUNS: &[&str] = &["Conversation", "Call", "Camera", "Status", "Link", "Poll", "Details", "Threads", "Favorites", "Notifications", "Sounds", "Microphone"];

fn corpus() -> Vec<Candidate> {
    let mut candidates = Vec::with_capacity(2_300);
    for index in 0..2_000usize {
        let person = |offset: usize| format!("{} {}", FIRST[(index * 7 + offset * 3) % FIRST.len()], LAST[(index * 11 + offset * 5) % LAST.len()]);
        let title = if index % 3 == 0 { person(0) } else { format!("{} {}", TOPICS[index % TOPICS.len()], index / TOPICS.len()) };
        let entry = Entry::new(format!("conv:lab:{index:05}"), Kind::Place, title)
            .terms((1..6).map(person))
            .rank_offset(u8::from(index % 7 == 0));
        candidates.push(Candidate::new(entry));
    }
    for index in 0..300usize {
        let title = format!("{} {} {}", VERBS[index % VERBS.len()], NOUNS[(index / VERBS.len()) % NOUNS.len()], index);
        let kind = if index % 2 == 0 { Kind::Command } else { Kind::Setting };
        let entry = Entry::new(format!("cmd:{index}"), kind, title).aliases(["hang up", "ring"]).keywords(["sound", "autostart"]).destructive(index % 50 == 0);
        candidates.push(Candidate::new(entry));
    }
    candidates
}

#[test]
fn a_keystroke_is_ranked_well_within_a_frame() {
    let candidates = corpus();
    let now = UNIX_EPOCH + Duration::from_secs(1_800_000_000);
    let mut store = Store::new();
    for index in (0..2_000).step_by(5) {
        store.picked(&format!("conv:lab:{index:05}"), "a", now - Duration::from_secs(index as u64 * 3_600));
    }
    let ranker = Ranker::new(&store, now);
    let texts = ["anna berg", "søren", "aarhus", "design rev", "dr", ">mu", "jm", "xyzzy"];
    let mut worst = Duration::ZERO;
    let mut total = Duration::ZERO;
    let mut keystrokes = 0u32;
    for text in texts {
        for end in text.char_indices().map(|(offset, character)| offset + character.len_utf8()) {
            let typed = &text[..end];
            // The best of three runs, so a busy machine does not fail the test by a moment's preemption.
            let mut best = Duration::MAX;
            let mut found = 0;
            for _ in 0..3 {
                let started = Instant::now();
                let hits = ranker.rank(&Query::parse(typed), &candidates);
                best = best.min(started.elapsed());
                found = hits.len();
            }
            println!("{typed:>12}: {found:>5} rows in {:>7.3} ms", best.as_secs_f64() * 1_000.0);
            worst = worst.max(best);
            total += best;
            keystrokes += 1;
        }
    }
    println!("worst {:.3} ms, mean {:.3} ms over {keystrokes} keystrokes", worst.as_secs_f64() * 1_000.0, total.as_secs_f64() * 1_000.0 / f64::from(keystrokes));
    assert!(worst < Duration::from_millis(8), "a keystroke took {worst:?}, more than half a frame");

    let started = Instant::now();
    let folded = corpus();
    let folding = started.elapsed();
    println!("folding {} entries once: {:.3} ms", folded.len(), folding.as_secs_f64() * 1_000.0);
    assert!(folding < Duration::from_millis(50));
    let started = Instant::now();
    let initial = ranker.initial(&candidates[..2_000], 8);
    println!("the initial list: {} rows in {:.3} ms", initial.len(), started.elapsed().as_secs_f64() * 1_000.0);
}
