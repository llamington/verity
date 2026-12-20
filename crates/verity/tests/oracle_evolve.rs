//! Evolving PKHeX-built legal Pokémon: PKHeX must accept every evolution whose needs are met,
//! and refuse it while a level is missing. Skips without the oracle or the data blobs.

use std::collections::{BTreeMap, HashMap};
use std::ffi::OsStr;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

use verity::data::{GameData, Strings};
use verity::evolve::{Target, evolve, targets};
use verity::legality::verdict::{self, Blob};
use verity::pkm::derived::exp_for_level;
use verity::pkm::{Format, Pkm};

fn root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..")
}

fn oracle(args: &[&OsStr]) -> Vec<u8> {
    let dotnet = std::env::var("DOTNET_ROOT")
        .unwrap_or_else(|_| format!("{}/.dotnet", std::env::var("HOME").unwrap()));
    let out = Command::new(root().join("tools/pkhex-oracle/bin/Release/net9.0/PkhexOracle"))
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

fn ready() -> bool {
    let ok = root()
        .join("tools/pkhex-oracle/bin/Release/net9.0/PkhexOracle")
        .exists()
        && root().join("data/blobs/names5.bin").exists();
    if !ok {
        eprintln!("skipping: oracle or data blobs not built");
    }
    ok
}

struct Rng(u64);
impl Rng {
    fn below(&mut self, n: usize) -> usize {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        (self.0 % n as u64) as usize
    }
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

/// Runs an oracle generator: its arguments before and after the output folder.
fn generate(before: &[&str], dir: &Path, after: &[&str]) {
    let mut args: Vec<&OsStr> = before.iter().map(|a| a.as_ref()).collect();
    args.push(dir.as_os_str());
    args.extend(after.iter().map(|a| -> &OsStr { a.as_ref() }));
    oracle(&args);
}

/// Evolves the Pokémon `build` writes to a folder, and compares with PKHeX. Returns how many met
/// and unmet evolutions were checked.
fn parity(label: &str, format: Format, build: impl Fn(&Path)) -> (usize, usize) {
    let (game, names, ext) = match format {
        Format::Pk4 => ("hgss.bin", "names4.bin", "pk4"),
        Format::Pk5 => ("b2w2.bin", "names5.bin", "pk5"),
    };
    let blobs = root().join("data/blobs");
    let game = fs::read(blobs.join(game)).unwrap();
    let game = GameData::load(&game).unwrap();
    let names = fs::read(blobs.join(names)).unwrap();
    let names = Strings::load(&names).unwrap();

    let tmp = std::env::temp_dir().join(format!("verity-evolve-{label}-{}", std::process::id()));
    let _ = fs::remove_dir_all(&tmp);
    let (legal, out) = (tmp.join("legal"), tmp.join("out"));
    fs::create_dir_all(&out).unwrap();
    build(&legal);

    let mut files: Vec<PathBuf> = fs::read_dir(&legal)
        .unwrap()
        .map(|e| e.unwrap().path())
        .collect();
    files.sort();
    let mut r = Rng(0x9E37_79B9);
    let mut cases: Vec<(String, String, Target, Pkm)> = Vec::new();
    for (i, f) in files.iter().enumerate() {
        let mut pk = Pkm::from_decrypted(format, &fs::read(f).unwrap()).unwrap();
        if pk.is_egg() {
            assert!(targets(&game, &pk).is_empty(), "eggs don't evolve");
            continue;
        }
        let pi = game.species_form(pk.species(), pk.form());
        let level = pk.level(&pi.base_info());
        // Stay put a third of the time, to reach evolutions that still need a level.
        if r.below(3) != 0 {
            let to = level + r.below(101 - level as usize) as u8;
            pk.set_exp(exp_for_level(to, pi.growth()).max(pk.exp()));
        }
        pk.refresh_checksum();
        let base = format!("{i:05}_base.{ext}");
        fs::write(out.join(&base), &pk.decrypted()[..136]).unwrap();
        for t in targets(&game, &pk) {
            let mut e = pk.clone();
            assert!(evolve(&game, &mut e, t.species, &names));
            e.refresh_checksum();
            assert_eq!((e.species(), e.form()), (t.species, t.form));
            assert_eq!((e.exp(), e.moves()), (pk.exp(), pk.moves()));
            let name = format!("{i:05}_{}.{ext}", t.species);
            fs::write(out.join(&name), &e.decrypted()[..136]).unwrap();
            cases.push((base.clone(), name, t, e));
        }
    }

    let verdicts = judge(&out);
    let data: HashMap<&str, Vec<u8>> = verdict::blobs_for(5)
        .map(|b| {
            let f = blobs.join(format!("{}.bin", b.file()));
            (b.file(), fs::read(f).unwrap())
        })
        .collect();
    let blob = |b: Blob| data.get(b.file()).map(Vec::as_slice);
    let (c4, c5) = (verdict::context4(blob), verdict::context5(blob));
    let generation = if format == Format::Pk4 { 4 } else { 5 };
    let refuses = |pk: &Pkm| {
        verdict::check(generation, pk, c4.as_ref(), c5.as_ref())
            .is_ok_and(|r| !r.invalid.is_empty())
    };
    let (mut met, mut unmet, mut refused) = (0, 0, 0);
    let mut bad: BTreeMap<String, Vec<String>> = BTreeMap::new();
    for (base, name, t, pk) in &cases {
        // Only judge evolutions of Pokémon that were legal before them.
        if !verdicts[base]["valid"].as_bool().unwrap() {
            continue;
        }
        let v = &verdicts[name];
        let transferred = matches!(v["enc_kind"].as_str().unwrap(), k if k.ends_with('3'))
            || label == "transfer5";
        let valid = v["valid"].as_bool().unwrap();
        let ok = match t.need {
            None => {
                met += 1;
                // Some conditions are left to legality: an evolution by knowing a move it can't
                // have had, or two evolutions in one level. Verity must refuse what PKHeX does.
                if !valid {
                    refused += 1;
                }
                valid || refuses(pk)
            }
            Some(_) => {
                unmet += 1;
                // PKHeX may take it for one met as the evolved species, or evolved before its
                // transfer.
                let met_evolved = v["enc_species"] == t.species;
                !valid || met_evolved || transferred
            }
        };
        if !ok {
            bad.entry(format!("{} need {:?}", t.species, t.need))
                .or_default()
                .push(format!("{name} {} {}", v["enc_kind"], v["report"]));
        }
    }
    eprintln!(
        "{label}: {met} met ({refused} refused by both), {unmet} unmet, {} kinds differ",
        bad.len()
    );
    for (k, v) in bad.iter().take(25) {
        eprintln!("  {k}: {}x, e.g. {}", v.len(), v[0]);
    }
    assert!(
        bad.is_empty(),
        "{label}: PKHeX disagrees (folder {})",
        out.display()
    );
    let _ = fs::remove_dir_all(&tmp);
    (met, unmet)
}

fn parity4(label: &str, before: &[&str], after: &[&str]) {
    if ready() {
        let (met, unmet) = parity(label, Format::Pk4, |d| generate(before, d, after));
        assert!(met > 0 && unmet > 0, "too little evolved");
    }
}

fn parity5(mode: &str) {
    if ready() {
        let before = ["gen-origin5", "1500", "7"];
        let (met, unmet) = parity(&format!("g5-{mode}"), Format::Pk5, |d| {
            generate(&before, d, &[mode]);
        });
        assert!(met > 0 && unmet > 0, "too little evolved");
    }
}

#[test]
fn sinnoh_wild() {
    let args = ["gen-wild4", "Encounters4DPPt", "SlotsPt", "1500", "7"];
    parity4("pt", &args, &[]);
}

#[test]
fn johto_wild() {
    let args = ["gen-wild4", "Encounters4HGSS", "SlotsHG", "1500", "7"];
    parity4("hg", &args, &[]);
}

#[test]
fn eggs_do_not_evolve() {
    if ready() {
        let checked = parity("egg4", Format::Pk4, |d| {
            generate(&["gen-egg4", "300", "7"], d, &[]);
        });
        assert_eq!(checked, (0, 0));
    }
}

#[test]
fn gen4_gifts() {
    parity4("gift4", &["gen-gift4", "1500", "7"], &[]);
}

#[test]
fn pal_park() {
    parity4("pal", &["gen-slot3", "1500", "7"], &["slot"]);
}

/// Wild Gen 4 Pokémon sent through Poké Transfer.
#[test]
fn transferred_to_gen5() {
    if !ready() {
        return;
    }
    let (met, unmet) = parity("transfer5", Format::Pk5, |d| {
        let src = d.with_file_name("src");
        let wild = ["gen-wild4", "Encounters4DPPt", "SlotsPt", "1500", "9"];
        generate(&wild, &src, &[]);
        generate(&["convert5", src.to_str().unwrap()], d, &["8"]);
    });
    assert!(met > 0 && unmet > 0, "too little evolved");
}

#[test]
fn gen5_wild() {
    parity5("slot");
}

#[test]
fn gen5_static() {
    parity5("static");
}

#[test]
fn gen5_eggs() {
    parity5("egg");
}

#[test]
fn gen5_gifts() {
    parity5("gift");
}
