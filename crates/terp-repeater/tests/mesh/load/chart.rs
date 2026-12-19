//! The chart of the README and its tables, as text. `table.rs` measures them.
use super::{Attack, Village};
use std::fmt::Write;

/// The village, real messages a minute, the spam and its rate, and what to call
/// the case.
pub const CASES: [(Village, u64, Attack, u64, &str); 12] = [
    (Village::Phone, 10, Attack::None, 0, "Normal traffic"),
    (Village::Phone, 30, Attack::None, 0, "Busy traffic"),
    (
        Village::Spread,
        30,
        Attack::None,
        0,
        "Busy, from several places",
    ),
    (
        Village::Mixed,
        30,
        Attack::None,
        0,
        "Busy, half official repeaters",
    ),
    (
        Village::Spread,
        45,
        Attack::None,
        0,
        "Very busy, several places",
    ),
    (
        Village::Phone,
        5,
        Attack::Replay(500),
        25,
        "Replayed messages",
    ),
    (
        Village::Phone,
        5,
        Attack::Replay(500),
        100,
        "Many replayed messages",
    ),
    (Village::Phone, 5, Attack::Advert, 25, "Adverts of one node"),
    (
        Village::Phone,
        5,
        Attack::PublicJunk,
        25,
        "Junk on the Public channel",
    ),
    (
        Village::Direct,
        2,
        Attack::Direct,
        25,
        "Flooded direct-message spam",
    ),
    (
        Village::Phone,
        5,
        Attack::Junk,
        25,
        "Junk on an unknown channel",
    ),
    (
        Village::Phone,
        5,
        Attack::Region,
        25,
        "Messages in another region",
    ),
];

/// The percentage delivered by the official firmware and by ours, of each case.
pub type Delivered = [[f64; 2]; CASES.len()];

fn note(real: u64, rate: u64) -> String {
    match rate {
        0 => format!("{real} messages a minute"),
        _ => format!("{rate} a minute, next to {real} real ones"),
    }
}

fn labels() -> impl Iterator<Item = String> {
    CASES
        .iter()
        .map(|&(_, real, _, rate, title)| format!("{title}, {}", note(real, rate)))
}

/// As printed, so that the chart and the tables agree on every digit.
fn rounded(value: f64) -> f64 {
    format!("{value:.1}").parse().unwrap()
}

pub fn markdown(delivered: &Delivered) -> String {
    let mut text =
        "| Real messages that arrive | Official | Terp |\n| --- | --- | --- |\n".to_owned();
    for (label, [official, ours]) in labels().zip(delivered) {
        writeln!(text, "| {label} | {official:.1}% | {ours:.1}% |").unwrap();
    }
    text
}

/// The label and both numbers of every row of `markdown`. Other lines are
/// skipped, as the base of a pull request may have another table.
pub fn parse(markdown: &str) -> Vec<(&str, [f64; 2])> {
    let number = |cell: &str| cell.strip_suffix('%')?.parse().ok();
    markdown
        .lines()
        .filter_map(|line| {
            let mut cells = line.strip_prefix("| ")?.strip_suffix(" |")?.split(" | ");
            let label = cells.next()?;
            Some((label, [number(cells.next()?)?, number(cells.next()?)?]))
        })
        .collect()
}

/// Both firmwares, and the change of ours from the numbers of the base branch.
pub fn changes(base: Option<&str>, delivered: &Delivered) -> String {
    let base = parse(base.unwrap_or_default());
    let mut text = "### Terp against the official firmware\n\n\
        | Real messages that arrive | Official | Terp | Terp, change |\n\
        | --- | --- | --- | --- |\n"
        .to_owned();
    for (label, &[official, ours]) in labels().zip(delivered) {
        let change = match base.iter().find(|row| row.0 == label) {
            Some(&(_, [_, before])) => {
                let change = rounded(rounded(ours) - before);
                match change.abs() {
                    0.0 => "none".to_owned(),
                    size if size >= 1.0 => format!("**{change:+.1}**"),
                    _ => format!("{change:+.1}"),
                }
            }
            None => "–".to_owned(),
        };
        writeln!(text, "| {label} | {official:.1}% | {ours:.1}% | {change} |").unwrap();
    }
    text + "\nThe change is in points against the base branch, \"–\" where that has no number. \
        Changes of 1 point or more are bold.\n"
}

/// The height of the chart.
const HEIGHT: usize = 88 + 62 * CASES.len();

const SVG_START: &str = r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 720 HEIGHT" role="img" aria-label="Real messages that arrive, official firmware and Terp">
<style>
:root{--bg:#fff;--ink:#191919;--soft:#666;--grid:#e7e7e7;--official:#f47230;--ours:#257de0}
@media(prefers-color-scheme:dark){:root{--bg:#191919;--ink:#efefef;--soft:#9c9c9c;--grid:#303030;--official:#e76624;--ours:#338ced}}
text{font:14px system-ui,sans-serif;fill:var(--ink)}.soft{font-size:12px;fill:var(--soft)}.title{font-size:16px;font-weight:600}.ours{fill:var(--ours)}.official{fill:var(--official)}line{stroke:var(--grid)}
</style>
<rect width="720" height="HEIGHT" rx="8" fill="var(--bg)"/>
<text class="title" x="20" y="30">Real messages that arrive</text>
<rect class="official" x="400" y="19" width="12" height="12" rx="2"/><text x="418" y="30">Official</text>
<rect class="ours" x="500" y="19" width="12" height="12" rx="2"/><text x="518" y="30">Terp</text>
"#;

/// A bar for each firmware and case, 4 pixels a percent.
pub fn svg(delivered: &Delivered) -> String {
    let mut text = SVG_START.replace("HEIGHT", &HEIGHT.to_string());
    for percent in [0, 25, 50, 75, 100] {
        let x = 250 + 4 * percent;
        writeln!(
            text,
            r#"<line x1="{x}" y1="52" x2="{x}" y2="{}"/><text class="soft" x="{x}" y="{}" text-anchor="middle">{percent}%</text>"#,
            HEIGHT - 26,
            HEIGHT - 10
        )
        .unwrap();
    }
    for (index, (&(_, real, _, rate, title), values)) in CASES.iter().zip(delivered).enumerate() {
        let top = 62 + 62 * index;
        writeln!(
            text,
            r#"<text x="20" y="{}">{title}</text><text class="soft" x="20" y="{}">{}</text>"#,
            top + 17,
            top + 34,
            note(real, rate)
        )
        .unwrap();
        for ((class, y), &value) in [("official", top), ("ours", top + 20)]
            .into_iter()
            .zip(values)
        {
            // The rounded end of the bar is 4 pixels wide.
            let width = (4.0 * rounded(value) - 4.0).max(0.0);
            writeln!(
                text,
                r#"<path class="{class}" d="M250 {y}h{width:.1}q4 0 4 4v10q0 4 -4 4h-{width:.1}z"/><text x="{:.1}" y="{}">{value:.1}%</text>"#,
                width + 261.0,
                y + 14
            )
            .unwrap();
        }
    }
    text + "</svg>\n"
}

#[test]
fn the_chart_shows_the_numbers_of_the_table() {
    let pages = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../docs/src");
    let read = |name| std::fs::read_to_string(pages.join(name)).unwrap();
    let table = read("performance.md");
    let rows: Vec<_> = parse(&table).iter().map(|row| row.1).collect();
    let delivered: Delivered = rows.try_into().unwrap();
    assert_eq!(markdown(&delivered), table);
    assert_eq!(svg(&delivered), read("performance.svg"));
}

#[test]
fn changes_from_the_base_stand_out_from_a_point() {
    let base = markdown(&[[50.0, 50.0]; CASES.len()]);
    let mut now = [[50.0, 50.0]; CASES.len()];
    now[0] = [60.0, 51.0];
    now[1] = [50.0, 49.1];
    let text = changes(Some(&base), &now);
    assert!(text.contains("| 60.0% | 51.0% | **+1.0** |"), "{text}");
    assert!(text.contains("| 49.1% | -0.9 |"), "{text}");
    assert!(text.contains("| 50.0% | 50.0% | none |"), "{text}");
    assert!(changes(None, &now).contains("| 51.0% | – |"));
    assert!(changes(Some("| Other | 1% |"), &now).contains("| 51.0% | – |"));
}
