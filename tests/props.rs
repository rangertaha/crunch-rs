// Property tests for the generators, the estimates and output splitting.

use std::io;

use crunch_rs::{
    Estimate, LineSink, SplitSink, brute_start, estimate_brute, estimate_pattern, estimate_permute,
    generate_brute, generate_pattern, generate_permute, max_split_files, parse_size,
    pattern_positions_with, pattern_start, unique_chars,
};
use proptest::prelude::*;

struct Collect(Vec<String>);

impl LineSink for Collect {
    fn write_line(&mut self, line: &str) -> io::Result<()> {
        self.0.push(line.to_string());
        Ok(())
    }
}

fn tally(lines: &[String]) -> Estimate {
    Estimate {
        lines: lines.len() as u128,
        bytes: lines.iter().map(|l| l.len() as u128 + 1).sum(),
    }
}

/// True when no character repeats more than `max` times in a row.
fn runs_within(s: &str, max: usize) -> bool {
    let chars: Vec<char> = s.chars().collect();
    chars.chunk_by(|a, b| a == b).all(|run| run.len() <= max)
}

/// Generation order of a brute-force line: shorter first, then by charset
/// position from the left.
fn brute_key(line: &str, set: &[char]) -> (usize, Vec<usize>) {
    let idx: Vec<usize> = line
        .chars()
        .map(|c| set.iter().position(|&x| x == c).unwrap())
        .collect();
    (idx.len(), idx)
}

fn charset() -> impl Strategy<Value = Vec<char>> {
    // Mixed one-, two- and three-byte characters, possibly repeated.
    proptest::collection::vec(
        prop::sample::select(vec!['a', 'b', 'c', 'é', '€', 'z']),
        1..5,
    )
    .prop_map(|v| unique_chars(&v.into_iter().collect::<String>()))
}

fn dupes() -> impl Strategy<Value = Option<usize>> {
    prop_oneof![Just(None), (1usize..4).prop_map(Some)]
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(256))]

    #[test]
    fn brute_output_matches_estimate_order_and_start(
        set in charset(),
        min in 0usize..4,
        extra in 0usize..2,
        max_dupes in dupes(),
        pick in any::<prop::sample::Index>(),
    ) {
        let max = min.max(1) + extra;
        let mut all = Collect(Vec::new());
        generate_brute(&set, min, max, None, None, &mut all).unwrap();
        let all = all.0;

        // Strictly increasing in generation order: sorted, no duplicates.
        let keys: Vec<_> = all.iter().map(|l| brute_key(l, &set)).collect();
        prop_assert!(keys.windows(2).all(|w| w[0] < w[1]));

        // Resuming from any line gives exactly the rest of the output, and
        // the estimate matches what is written, with or without -d.
        let start = &all[pick.index(all.len())];
        let si = brute_start(&set, min, max, Some(start)).unwrap();
        let mut from = Collect(Vec::new());
        generate_brute(&set, min, max, Some(start), max_dupes, &mut from).unwrap();
        let pos = all.iter().position(|l| l == start).unwrap();
        let expected: Vec<String> = all[pos..]
            .iter()
            .filter(|l| max_dupes.is_none_or(|d| runs_within(l, d)))
            .cloned()
            .collect();
        prop_assert_eq!(&from.0, &expected);
        prop_assert_eq!(estimate_brute(&set, min, max, si.as_deref(), max_dupes), tally(&from.0));

        let mut filtered = Collect(Vec::new());
        generate_brute(&set, min, max, None, max_dupes, &mut filtered).unwrap();
        prop_assert_eq!(estimate_brute(&set, min, max, None, max_dupes), tally(&filtered.0));
    }

    #[test]
    fn pattern_output_matches_estimate_and_start(
        pattern in proptest::collection::vec(
            prop::sample::select(vec!['@', ',', '%', 'x', 'é', '@']), 1..4),
        lower in charset(),
        max_dupes in dupes(),
        pick in any::<prop::sample::Index>(),
    ) {
        let pattern: String = pattern.into_iter().collect();
        let pos = pattern_positions_with(&pattern, &lower);
        let mut all = Collect(Vec::new());
        generate_pattern(&pos, None, None, &mut all).unwrap();
        let all = all.0;
        prop_assert_eq!(all.len() as u128, pos.iter().map(|p| p.len() as u128).product::<u128>());
        for line in &all {
            prop_assert_eq!(line.chars().count(), pos.len());
            for (c, set) in line.chars().zip(&pos) {
                prop_assert!(set.contains(&c));
            }
        }
        let mut sorted = all.clone();
        sorted.dedup();
        prop_assert_eq!(sorted.len(), all.len());

        let start = &all[pick.index(all.len())];
        let si = pattern_start(&pos, Some(start)).unwrap();
        let mut from = Collect(Vec::new());
        generate_pattern(&pos, Some(start), max_dupes, &mut from).unwrap();
        let at = all.iter().position(|l| l == start).unwrap();
        let expected: Vec<String> = all[at..]
            .iter()
            .filter(|l| max_dupes.is_none_or(|d| runs_within(l, d)))
            .cloned()
            .collect();
        prop_assert_eq!(&from.0, &expected);
        prop_assert_eq!(estimate_pattern(&pos, si.as_deref(), max_dupes), tally(&from.0));
    }

    #[test]
    fn permutations_are_complete(words in proptest::collection::vec("[a-cé]{0,2}", 1..5)) {
        let mut out = Collect(Vec::new());
        generate_permute(&words, &mut out).unwrap();
        prop_assert_eq!(estimate_permute(&words), tally(&out.0));
        // Every line is the words in some order, and every order appears
        // (lines repeat only when words do).
        let n = words.len();
        let mut orders = std::collections::BTreeSet::new();
        fn perms(rest: Vec<usize>, acc: Vec<usize>, out: &mut Vec<Vec<usize>>) {
            if rest.is_empty() {
                out.push(acc);
                return;
            }
            for i in 0..rest.len() {
                let mut r = rest.clone();
                let x = r.remove(i);
                let mut a = acc.clone();
                a.push(x);
                perms(r, a, out);
            }
        }
        let mut all = Vec::new();
        perms((0..n).collect(), Vec::new(), &mut all);
        for order in all {
            orders.insert(order.iter().map(|&i| words[i].as_str()).collect::<String>());
        }
        let got: std::collections::BTreeSet<String> = out.0.iter().cloned().collect();
        prop_assert_eq!(got, orders);
    }

    #[test]
    fn splits_concatenate_back(
        lines in proptest::collection::vec("[a-z€]{0,6}", 0..40),
        (max_lines, max_bytes) in prop_oneof![
            (1u64..6).prop_map(|l| (Some(l), None)),
            (1u64..30).prop_map(|b| (None, Some(b))),
            (1u64..6, 1u64..30).prop_map(|(l, b)| (Some(l), Some(b))),
        ],
    ) {
        let dir = std::env::temp_dir().join(format!(
            "crunch-rs-prop-{}-{:?}",
            std::process::id(),
            std::thread::current().id()
        ));
        std::fs::create_dir_all(&dir).unwrap();
        let base = dir.join("out");
        let mut sink = SplitSink::new(base.to_str().unwrap(), max_lines, max_bytes);
        for l in &lines {
            sink.write_line(l).unwrap();
        }
        sink.finish().unwrap();
        drop(sink);
        let mut names: Vec<_> = std::fs::read_dir(&dir).unwrap().map(|e| e.unwrap().path()).collect();
        names.sort();
        let parts: Vec<String> = names.iter().map(|p| std::fs::read_to_string(p).unwrap()).collect();
        std::fs::remove_dir_all(&dir).unwrap();

        let joined: String = lines.iter().map(|l| format!("{l}\n")).collect();
        prop_assert_eq!(parts.concat(), joined.clone());
        for part in &parts {
            let n = part.lines().count() as u64;
            prop_assert!(n >= 1);
            prop_assert!(max_lines.is_none_or(|m| n <= m));
            prop_assert!(n == 1 || max_bytes.is_none_or(|m| part.len() as u64 <= m));
        }
        let longest = lines.iter().map(|l| l.len() as u128 + 1).max().unwrap_or(1);
        let bound = max_split_files(lines.len() as u128, joined.len() as u128, longest, max_lines, max_bytes);
        prop_assert!(parts.len() as u128 <= bound);
    }

    #[test]
    fn size_parsing_round_trips(n in 0u64..1_000_000, unit in 0usize..7, upper in any::<bool>()) {
        let (suffix, mult) = [("", 1), ("b", 1), ("kb", 1000), ("mb", 1_000_000),
            ("gb", 1_000_000_000), ("kib", 1024), ("mib", 1 << 20)][unit];
        let text = format!("{n}{}", if upper { suffix.to_uppercase() } else { suffix.to_string() });
        prop_assert_eq!(parse_size(&text), Ok(n * mult));
    }

    #[test]
    fn size_parsing_never_panics(s in "\\PC{0,12}") {
        match parse_size(&s) {
            Ok(_) => prop_assert!(s.trim().starts_with(|c: char| c.is_ascii_digit() || c == '+')),
            Err(e) => prop_assert!(e.starts_with("invalid size: "), "{}", e),
        }
    }
}
