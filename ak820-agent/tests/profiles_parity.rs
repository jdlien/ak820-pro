//! The profiles port against its oracle, `hostagent/ak820profiles.py`.
//!
//! `scripts/gen_profiles_corpus.py` runs the Python's own functions over seeded
//! random blocks (every geometry, damaged records, the newer fields the
//! fallbacks remove) and writes each answer to
//! `tests/fixtures/profiles_corpus.json`; the Rust must give the same, an error
//! where the Python raised one (the messages differ, not the outcomes).

use ak820_agent::firmware::profiles as p;
use serde_json::Value;

fn hex(s: &str) -> Vec<u8> {
    (0..s.len()).step_by(2).map(|i| u8::from_str_radix(&s[i..i + 2], 16).unwrap()).collect()
}

fn to_hex(b: &[u8]) -> String {
    b.iter().map(|x| format!("{x:02x}")).collect()
}

fn corpus() -> Value {
    serde_json::from_str(include_str!("fixtures/profiles_corpus.json")).unwrap()
}

const GEOMS: [(usize, u8); 4] = [(4, p::MAGIC_V1), (8, p::MAGIC_V2), (8, p::MAGIC_V3), (8, p::MAGIC_V4)];

#[test]
fn every_block_converts_checks_and_normalizes_as_the_python_does() {
    let c = corpus();
    let blocks = c["blocks"].as_array().unwrap();
    assert!(blocks.len() >= 200);
    let (mut oks, mut errs) = (0, 0);
    for (i, case) in blocks.iter().enumerate() {
        let b = hex(case["block"].as_str().unwrap());
        assert_eq!(p::check_records(&b).is_ok(), case["check"].get("ok").is_some(), "case {i}: check_records");
        assert_eq!(p::held(&b) as u64, case["held"].as_u64().unwrap(), "case {i}: held");
        for (g, want) in GEOMS.iter().zip(case["convert"].as_array().unwrap()) {
            let got = p::convert(&b, &p::Geometry::new(g.0, g.1));
            match want.get("ok") {
                Some(ok) => {
                    oks += 1;
                    assert_eq!(to_hex(&got.unwrap()), ok.as_str().unwrap(), "case {i}: convert to {g:?}");
                }
                None => {
                    errs += 1;
                    assert!(got.is_err(), "case {i}: convert to {g:?} should refuse: {}", want["err"]);
                }
            }
        }
        if let Some(n) = case.get("normalized") {
            assert_eq!(to_hex(&p::normalized(&b)), n.as_str().unwrap(), "case {i}: normalized");
        }
        for ((at, bits, _), want) in p::FALLBACKS.iter().zip(case["without"].as_array().unwrap()) {
            assert_eq!(to_hex(&p::block_without(&b, *bits, *at)), want.as_str().unwrap(), "case {i}: block_without");
        }
        assert_eq!(p::block_refusable(&b), case["refusable"].as_bool().unwrap(), "case {i}: block_refusable");
    }
    assert!(oks > 100 && errs > 10, "the corpus exercises both outcomes: {oks} conversions, {errs} refusals");
}

#[test]
fn every_active_byte_converts_as_the_python_does() {
    let c = corpus();
    for row in c["active"].as_array().unwrap() {
        let v: Vec<u8> = row.as_array().unwrap().iter().map(|x| x.as_u64().unwrap() as u8).collect();
        assert_eq!(p::active_as(v[0], v[1], v[2]), v[3], "active_as({:#04x}, {:#04x}, {:#04x})", v[0], v[1], v[2]);
    }
}

#[test]
fn every_live_record_loses_its_fields_as_the_python_does() {
    let c = corpus();
    for case in c["lives"].as_array().unwrap() {
        let live: [u8; p::REC] = hex(case["live"].as_str().unwrap()).try_into().unwrap();
        for ((at, bits, _), want) in p::FALLBACKS.iter().zip(case["without"].as_array().unwrap()) {
            assert_eq!(to_hex(&p::rec_without(&live, *bits, *at)), want.as_str().unwrap());
        }
    }
}
