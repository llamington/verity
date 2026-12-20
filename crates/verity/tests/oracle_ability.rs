//! Switching the ability of PKHeX-built legal Pokémon: PKHeX must accept every result, and
//! nothing but the PID (and a Gen 4 wild catch's IVs) may change. Skips without the oracle or
//! the data blobs.

use std::collections::{BTreeMap, HashMap};
use std::ffi::OsStr;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

use verity::ability::{Judge, other, switch};
use verity::generate::api4::IvRequest;
use verity::generate::build4::Trainer4;
use verity::generate::egg4::{self, EggRequest};
use verity::generate::wild4::Rand;
use verity::legality::verdict::{self, Blob};
use verity::pkm::{Format, Pkm};

fn root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..")
}

fn exe() -> PathBuf {
    root().join("tools/pkhex-oracle/bin/Release/net9.0/PkhexOracle")
}

fn oracle(args: &[&OsStr]) -> Vec<u8> {
    let dotnet = std::env::var("DOTNET_ROOT")
        .unwrap_or_else(|_| format!("{}/.dotnet", std::env::var("HOME").unwrap()));
    let out = Command::new(exe())
        .env("DOTNET_ROOT", dotnet)
        .args(args)
        .output()
        .unwrap();
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    out.stdout
}

fn generate(before: &[&str], dir: &Path, after: &[&str]) {
    let mut args: Vec<&OsStr> = before.iter().map(|a| a.as_ref()).collect();
    args.push(dir.as_os_str());
    args.extend(after.iter().map(|a| -> &OsStr { a.as_ref() }));
    oracle(&args);
}

/// PKHeX's verdicts on the files in `dir`, by name.
fn judge(dir: &Path) -> HashMap<String, serde_json::Value> {
    let out = oracle(&["legality-batch".as_ref(), dir.as_os_str()]);
    String::from_utf8_lossy(&out)
        .lines()
        .map(|l| {
            let v: serde_json::Value = serde_json::from_str(l).unwrap();
            (v["file"].as_str().unwrap().to_string(), v)
        })
        .collect()
}

/// Switches what `build` writes to a folder. Returns how many switched and how many of those
/// offered found no match.
fn parity(label: &str, format: Format, build: impl Fn(&Path, &Judge)) -> (usize, usize) {
    let blobs = root().join("data/blobs");
    if !exe().exists() || !blobs.join("names5.bin").exists() {
        eprintln!("skipping: oracle or data blobs not built");
        return (1, 0);
    }
    let data: HashMap<&str, Vec<u8>> = verdict::blobs_for(5)
        .map(|b| {
            let f = blobs.join(format!("{}.bin", b.file()));
            (b.file(), fs::read(f).unwrap())
        })
        .collect();
    let blob = |b: Blob| data.get(b.file()).map(Vec::as_slice);
    let (c4, c5) = (verdict::context4(blob), verdict::context5(blob));
    let (generation, ext) = match format {
        Format::Pk4 => (4, "pk4"),
        Format::Pk5 => (5, "pk5"),
    };
    let j = Judge {
        generation,
        c4: c4.as_ref(),
        c5: c5.as_ref(),
    };

    let tmp = std::env::temp_dir().join(format!("verity-ability-{label}-{}", std::process::id()));
    let _ = fs::remove_dir_all(&tmp);
    let (legal, out) = (tmp.join("legal"), tmp.join("out"));
    fs::create_dir_all(&out).unwrap();
    build(&legal, &j);
    let mut files: Vec<PathBuf> = fs::read_dir(&legal)
        .unwrap()
        .map(|e| e.unwrap().path())
        .collect();
    files.sort();

    let (mut switched, mut none, mut shiny, mut points) = (0, 0, 0, 0);
    for (i, f) in files.iter().enumerate() {
        let mut pk = Pkm::from_decrypted(format, &fs::read(f).unwrap()).unwrap();
        pk.refresh_checksum();
        let Some(to) = other(&j, &pk) else {
            continue;
        };
        let ivs = pk.ivs().map(|v| v as u8);
        let Ok(s) = switch(&j, &pk, ivs, 30_000) else {
            none += 1;
            continue;
        };
        assert_eq!(s.ability, to);
        assert!(s.ivs_tied || s.ivs == ivs, "untied IVs stay");
        let mut new = pk.clone();
        new.set_pid(s.pid);
        new.set_ability(s.ability);
        new.set_ivs(s.ivs);
        new.refresh_checksum();
        assert_ne!(new.ability(), pk.ability());
        assert_eq!(
            (new.nature(), new.is_shiny(), new.gender()),
            (pk.nature(), pk.is_shiny(), pk.gender())
        );
        switched += 1;
        points += s.distance;
        shiny += usize::from(pk.is_shiny());
        fs::write(out.join(format!("{i:05}_a.{ext}")), &pk.decrypted()[..136]).unwrap();
        fs::write(out.join(format!("{i:05}_b.{ext}")), &new.decrypted()[..136]).unwrap();
    }

    let verdicts = judge(&out);
    let mut bad: BTreeMap<String, String> = BTreeMap::new();
    for (name, v) in &verdicts {
        let was = &verdicts[&name.replace("_b.", "_a.")];
        if was["valid"] == true && v["valid"] == false {
            bad.insert(name.clone(), format!("{} {}", v["enc_kind"], v["report"]));
        }
    }
    eprintln!(
        "{label}: {switched} of {} switched ({shiny} shiny), {none} without a match, {:.1} IV points on average, {} differ",
        files.len(),
        f64::from(points) / f64::from(switched.max(1)),
        bad.len()
    );
    for (k, v) in bad.iter().take(10) {
        eprintln!("  {k}: {v}");
    }
    assert!(
        bad.is_empty(),
        "{label}: PKHeX disagrees ({})",
        out.display()
    );
    let _ = fs::remove_dir_all(&tmp);
    (switched as usize, none)
}

fn check(label: &str, format: Format, before: &[&str], after: &[&str]) {
    let (switched, _) = parity(label, format, |d, _| generate(before, d, after));
    assert!(switched > 0, "{label}: nothing switched");
}

#[test]
fn sinnoh_wild() {
    let args = ["gen-wild4", "Encounters4DPPt", "SlotsPt", "150", "3"];
    check("pt", Format::Pk4, &args, &[]);
}

#[test]
fn johto_wild() {
    let args = ["gen-wild4", "Encounters4HGSS", "SlotsHG", "150", "3"];
    check("hg", Format::Pk4, &args, &[]);
}

#[test]
fn unhatched_eggs_and_pal_park_stay() {
    for (label, args, after) in [
        ("egg4", ["gen-egg4", "200", "3"], [].as_slice()),
        ("pal", ["gen-slot3", "200", "3"], ["slot"].as_slice()),
    ] {
        let (switched, none) = parity(label, Format::Pk4, |d, _| generate(&args, d, after));
        assert!(!exe().exists() || (switched, none) == (0, 0), "{label}");
    }
}

#[test]
fn gen5_wild() {
    check(
        "g5-slot",
        Format::Pk5,
        &["gen-origin5", "1000", "3"],
        &["slot"],
    );
}

#[test]
fn gen5_static() {
    check(
        "g5-static",
        Format::Pk5,
        &["gen-origin5", "1000", "3"],
        &["static"],
    );
}

#[test]
fn gen5_eggs() {
    check(
        "g5-egg",
        Format::Pk5,
        &["gen-origin5", "1000", "3"],
        &["egg"],
    );
}

#[test]
fn gen5_gifts() {
    check(
        "g5-gift",
        Format::Pk5,
        &["gen-origin5", "1000", "3"],
        &["gift"],
    );
}

/// Makes the PKHeX-built Pokémon in `dir` shiny by changing the trainer's secret ID.
fn make_shiny(dir: &Path) {
    for f in fs::read_dir(dir).unwrap() {
        let f = f.unwrap().path();
        let mut pk = Pkm::from_decrypted(Format::Pk4, &fs::read(&f).unwrap()).unwrap();
        let pid = pk.pid();
        pk.set_ids(pk.tid(), pk.tid() ^ (pid >> 16) as u16 ^ pid as u16);
        pk.refresh_checksum();
        assert!(pk.is_shiny());
        fs::write(&f, &pk.decrypted()[..136]).unwrap();
    }
}

#[test]
fn shiny_wild_stay_shiny() {
    let args = ["gen-wild4", "Encounters4DPPt", "SlotsPt", "150", "5"];
    let (switched, none) = parity("shiny4", Format::Pk4, |d, _| {
        generate(&args, d, &[]);
        make_shiny(d);
    });
    assert!(
        switched > 2 * none,
        "{switched} switched, {none} without a match"
    );
}

/// Hatched Gen 4 eggs, a fifth of them shiny.
#[test]
fn gen4_hatched() {
    let build = |d: &Path, j: &Judge| {
        let ctx = j.c4.unwrap();
        fs::create_dir_all(d).unwrap();
        let mut r = Rand::new(11);
        for i in 0..600u64 {
            let mut name_raw = [0xFFFFu16; 8];
            name_raw[..3].copy_from_slice(&[0x0135, 0x0136, 0x0137]);
            let tr = Trainer4 {
                name_raw,
                tid: r.next_u32() as u16,
                sid: r.next_u32() as u16,
                gender: 0,
                language: 2,
            };
            let req = EggRequest {
                version: [10u8, 11, 12, 7, 8][i as usize % 5],
                species: 1 + (r.next_u32() % 490) as u16,
                nature: None,
                gender: None,
                ability: None,
                shiny: i.is_multiple_of(5),
                ivs: IvRequest::Random,
                moves: None,
                hatched: true,
                hatch_location: None,
                egg_date: [10, 4, 15],
                met_date: [10, 4, 16],
                seed: i,
                budget: 20_000,
            };
            // Species that can't hatch are refused.
            if let Ok(pk) = egg4::generate(ctx, &tr, &req) {
                fs::write(d.join(format!("{i:05}.pk4")), &pk.decrypted()[..136]).unwrap();
            }
        }
    };
    let (switched, _) = parity("hatched4", Format::Pk4, build);
    assert!(switched > 0);
}
