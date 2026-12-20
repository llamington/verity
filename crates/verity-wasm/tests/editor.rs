//! The web editor's logic (`Editor`), natively: request parsing, the nickname and date rules,
//! preview/apply, adding Pokémon and saving. The page's JS wrapper (`Session`) only converts
//! types. Tests skip without the data blobs (`data/blobs`) or the corpus saves.

use std::fs;
use std::path::PathBuf;

use verity::save::Save;
use verity_wasm::{EditRequest, Editor, EggAdd, Invalid, MetRequest, WildAdd, attach_blob};

fn root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..")
}

/// Attaches every blob the editor reads (each test runs on its own thread, so its own store).
fn attach_all(game: &str) -> Option<()> {
    let dir = root().join("data/blobs");
    attach_blob("strings", fs::read(dir.join("strings_en.bin")).ok()?).unwrap();
    for name in [
        game,
        "dp",
        "pt",
        "hgss",
        "bw",
        "b2w2",
        "moves4",
        "moves5",
        "enc_dppt",
        "enc_hgss",
        "enc_bw",
        "enc_b2w2",
        "enc_dr",
        "names4",
        "names5",
        "gifts4",
        "gifts5",
        "events4",
        "events5",
        "g3_origin",
    ] {
        attach_blob(name, fs::read(dir.join(format!("{name}.bin"))).ok()?).unwrap();
    }
    Some(())
}

fn open(file: &str, game: &str) -> Option<Editor> {
    attach_all(game)?;
    let bytes = fs::read(root().join("corpus/real/pkhex-avalonia").join(file)).ok()?;
    Some(Editor::new(bytes).unwrap())
}

fn err(why: &str) -> Invalid {
    Invalid(why.into())
}

fn first_empty_box_slot(ed: &mut Editor) -> (i32, u8) {
    for b in 0..ed.overview().unwrap().box_count as u8 {
        let view = ed.box_view(b).unwrap();
        if let Some(s) = view.slots.iter().position(Option::is_none) {
            return (i32::from(b), s as u8);
        }
    }
    panic!("no empty box slot")
}

// ---- blobs and opening -------------------------------------------------------------------------

#[test]
fn attach_checks_what_it_can_and_keeps_the_first() {
    assert!(attach_blob("strings", vec![0; 16]).is_err());
    assert!(attach_blob("pt", vec![0; 16]).is_err());
    // Other blobs are checked when a context is built from them.
    assert!(attach_blob("enc_dppt", vec![1, 2, 3]).is_ok());
    assert!(
        attach_blob("enc_dppt", vec![]).is_ok(),
        "a second attach is ignored"
    );
}

#[test]
fn junk_is_not_a_save() {
    assert!(Editor::new(vec![0; 1024]).is_err());
    assert!(Editor::new(vec![0xFF; 512 * 1024]).is_err());
}

// ---- read side ---------------------------------------------------------------------------------

#[test]
fn summary_names_everything_and_keeps_the_stored_stat_order() {
    let Some(mut ed) = open("gen4_platinum.sav", "pt") else {
        return;
    };
    let s = ed.summary(-1, 0).unwrap();
    assert!(s.mon.species_name.is_some() && s.nature.name.is_some());
    assert!(s.ability.name.is_some() && s.met_location.name.is_some());
    assert_eq!((s.ivs.len(), s.evs.len()), (6, 6));
    assert_eq!(s.stats.as_ref().map(Vec::len), Some(6));
    assert_eq!(s.ribbons.len(), 80);
    assert_eq!(
        s.ribbon_count as usize,
        s.ribbons.iter().filter(|r| **r).count()
    );
    assert!(s.moves.iter().all(|m| m.id == 0 || m.move_type.is_some()));
    assert!(ed.summary(-1, 6).is_err());
    let (b, slot) = first_empty_box_slot(&mut ed);
    assert_eq!(ed.summary(b, slot).err(), Some(err("no Pokémon there")));
}

#[test]
fn choices_match_the_game() {
    let Some(mut ed) = open("gen4_heartgold.sav", "hgss") else {
        return;
    };
    let c = ed.choices().unwrap();
    assert_eq!(c.held_items[0].id, 0, "none first");
    assert!(c.held_items.len() > 100 && c.moves.len() > 400);
    assert_eq!(c.balls.len(), 24, "Gen 4 has the HG/SS balls");
    assert_eq!((c.natures.len(), c.ribbons.len()), (25, 80));
    assert!(
        c.locations
            .iter()
            .any(|l| l.name.as_deref() == Some("New Bark Town"))
    );
    assert_eq!(
        ed.wizard_versions()
            .unwrap()
            .iter()
            .map(|v| v.id)
            .collect::<Vec<_>>(),
        [7, 8]
    );
}

// ---- edit requests -----------------------------------------------------------------------------

#[test]
fn an_empty_request_previews_the_pokemon_unchanged() {
    let Some(mut ed) = open("gen4_platinum.sav", "pt") else {
        return;
    };
    let before = ed.summary(-1, 0).unwrap();
    let p = ed.preview(-1, 0, &EditRequest::default()).unwrap();
    assert_eq!(p.issue, None);
    assert_eq!(p.legality.status, "legal");
    assert_eq!(
        (p.summary.pid, p.summary.ivs.clone()),
        (before.pid, before.ivs)
    );
}

#[test]
fn malformed_requests_are_refused_with_a_reason() {
    let Some(mut ed) = open("gen4_platinum.sav", "pt") else {
        return;
    };
    let mut bad = |e: EditRequest| ed.preview(-1, 0, &e).err().map(|e| e.0);
    let r = |f: fn(&mut EditRequest)| {
        let mut e = EditRequest::default();
        f(&mut e);
        e
    };
    assert_eq!(
        bad(r(|e| e.moves = Some(vec![1, 2, 3]))),
        Some("moves: 4 values expected".into())
    );
    assert_eq!(
        bad(r(|e| e.ivs = Some(vec![31; 5]))),
        Some("IVs: 6 values expected".into())
    );
    let date = "met date: YYYY-MM-DD between 2000 and 2099 expected";
    for d in ["2026-13-01", "1999-01-01", "2026-01", "soon", "2026-02-32"] {
        let e = EditRequest {
            met: Some(MetRequest {
                location: 1,
                level: 5,
                date: d.into(),
            }),
            ..EditRequest::default()
        };
        assert_eq!(bad(e).as_deref(), Some(date), "{d}");
    }
}

#[test]
fn nickname_rules() {
    let Some(mut ed) = open("gen4_platinum.sav", "pt") else {
        return;
    };
    let mut try_name = |n: &str| {
        let e = EditRequest {
            nickname: Some(n.into()),
            ..EditRequest::default()
        };
        ed.preview(-1, 0, &e).map(|p| p.summary.mon.nickname)
    };
    assert_eq!(try_name("Zappy"), Ok("Zappy".into()));
    assert_eq!(try_name("ABCDEFGHIJ").map(|n| n.len()), Ok(10));
    assert_eq!(
        try_name("ABCDEFGHIJK"),
        Err(err("nickname: at most 10 characters"))
    );
    assert_eq!(try_name(""), Err(err("nickname: empty")));
    assert_eq!(
        try_name("Zap€"),
        Err(err("nickname: Gen 4 can't store “€”"))
    );
    // Gen 5 stores UTF-16, so the same character is fine there.
    if let Some(mut w2) = open("gen5_white2.sav", "b2w2") {
        let e = EditRequest {
            nickname: Some("Zap€".into()),
            ..EditRequest::default()
        };
        assert!(w2.preview(-1, 0, &e).is_ok());
    }
}

#[test]
fn ribbon_flags_round_trip() {
    let Some(mut ed) = open("gen4_platinum.sav", "pt") else {
        return;
    };
    let mut flags = ed.summary(-1, 0).unwrap().ribbons;
    for i in [0, 17, 28, 59, 60, 79] {
        flags[i] = !flags[i];
    }
    let e = EditRequest {
        ribbons: Some(flags.clone()),
        ..EditRequest::default()
    };
    assert_eq!(ed.preview(-1, 0, &e).unwrap().summary.ribbons, flags);
}

#[test]
fn legal_mode_refuses_an_illegal_edit_and_game_safe_mode_writes_it() {
    let Some(mut ed) = open("gen4_platinum.sav", "pt") else {
        return;
    };
    let mut moves: Vec<u16> = ed
        .summary(-1, 0)
        .unwrap()
        .moves
        .iter()
        .map(|m| m.id)
        .collect();
    moves[0] = 147; // Spore
    let e = EditRequest {
        moves: Some(moves),
        ..EditRequest::default()
    };
    let p = ed.preview(-1, 0, &e).unwrap();
    assert_eq!((p.issue, p.legality.status.as_str()), (None, "illegal"));
    assert_eq!(p.legality.moves[0].how, "can't be learnt");

    assert_eq!(
        ed.apply(-1, 0, &e, true),
        Ok(Some("illegal (legal mode)".into()))
    );
    assert!(!ed.dirty());
    assert_eq!(ed.apply(-1, 0, &e, false), Ok(None));
    assert!(ed.dirty());
    assert_eq!(ed.summary(-1, 0).unwrap().moves[0].id, 147);

    let bytes = ed.finalize().unwrap();
    let mut reopened = Editor::new(bytes).unwrap();
    assert!(reopened.overview().unwrap().checksums_ok);
    assert_eq!(reopened.summary(-1, 0).unwrap().moves[0].id, 147);
}

#[test]
fn closest_ivs_needs_six_values_and_a_gen4_wild_catch() {
    let Some(mut ed) = open("gen4_platinum.sav", "pt") else {
        return;
    };
    assert_eq!(
        ed.closest_ivs(-1, 0, vec![31; 5]).err(),
        Some(err("six IVs expected"))
    );
    let fix = ed.closest_ivs(-1, 0, vec![31; 6]).unwrap();
    let e = EditRequest {
        ivs: Some(fix.ivs.clone()),
        pid: Some(fix.pid),
        ..EditRequest::default()
    };
    assert_eq!(ed.preview(-1, 0, &e).unwrap().legality.status, "legal");
}

/// A blank Platinum or Black save from the oracle's synthetic set, with `species` caught in an
/// empty box slot. Skips without the blobs or `corpus/synthetic`.
fn with_wild(file: &str, game: &str, version: u8, species: u16) -> Option<(Editor, i32, u8)> {
    attach_all(game)?;
    let bytes = fs::read(root().join("corpus/synthetic").join(file)).ok()?;
    let mut ed = Editor::new(bytes).unwrap();
    let (b, s) = first_empty_box_slot(&mut ed);
    assert_eq!(ed.add_wild(b, s, &wild(version, species)), Ok(None));
    Some((ed, b, s))
}

#[test]
fn switching_the_ability_keeps_the_rest_and_stays_legal() {
    // Bronzor: Levitate or Heatproof. Pidove: Big Pecks or Super Luck.
    for (file, game, version, species, gen4) in [
        ("platinum.sav", "pt", 12, 436, true),
        ("black.sav", "bw", 21, 519, false),
    ] {
        let Some((mut ed, b, s)) = with_wild(file, game, version, species) else {
            return;
        };
        let before = ed.summary(b, s).unwrap();
        let to = ed.other_ability(b, s).unwrap().unwrap();
        assert_ne!(to.id, before.ability.id);
        let ivs: Vec<u8> = before.ivs.iter().map(|v| *v as u8).collect();
        let sw = ed.switch_ability(b, s, ivs).unwrap();
        assert_eq!((u16::from(sw.ability), sw.ivs_tied), (to.id, gen4));
        assert!(gen4 || sw.distance == 0);
        let e = EditRequest {
            ability: Some(sw.ability),
            pid: Some(sw.pid),
            ivs: Some(sw.ivs),
            ..EditRequest::default()
        };
        assert_eq!(ed.apply(b, s, &e, true), Ok(None));
        let after = ed.summary(b, s).unwrap();
        assert_eq!(after.ability.name, to.name);
        assert_eq!(
            (after.nature.id, after.gender, after.mon.shiny),
            (before.nature.id, before.gender, before.mon.shiny)
        );
        // And back again.
        assert_eq!(
            ed.other_ability(b, s).unwrap().unwrap().id,
            before.ability.id
        );
    }
}

#[test]
fn one_ability_offers_no_switch() {
    // Haunter only has Levitate.
    let Some((mut ed, b, s)) = with_wild("platinum.sav", "pt", 12, 93) else {
        return;
    };
    assert!(ed.other_ability(b, s).unwrap().is_none());
    assert_eq!(
        ed.switch_ability(b, s, vec![0; 6]).err(),
        Some(err("Ability not available"))
    );
}

fn evolving(species: u16) -> EditRequest {
    EditRequest {
        evolve: Some(species),
        ..EditRequest::default()
    }
}

#[test]
fn a_trade_evolution_needs_no_trade() {
    let Some((mut ed, b, s)) = with_wild("platinum.sav", "pt", 12, 93) else {
        return;
    };
    let before = ed.preview(b, s, &EditRequest::default()).unwrap();
    assert_eq!(before.evolutions.len(), 1);
    assert_eq!(before.evolutions[0].species.name.as_deref(), Some("Gengar"));
    assert_eq!(before.evolutions[0].needs, None);

    let after = ed.preview(b, s, &evolving(94)).unwrap();
    assert_eq!(after.issue, None);
    assert_eq!(
        after.legality.status, "legal",
        "{:?}",
        after.legality.checks
    );
    assert_eq!(after.summary.mon.nickname, "GENGAR");
    assert_eq!(after.summary.pid, before.summary.pid);
    assert_eq!(
        ed.summary(b, s).unwrap().mon.species,
        93,
        "a preview writes nothing"
    );

    assert_eq!(ed.apply(b, s, &evolving(94), true), Ok(None));
    let bytes = ed.finalize().unwrap();
    let mut saved = bytes.clone();
    assert!(
        Save::open(&mut saved).unwrap().dex_caught(94),
        "in the Pokédex"
    );
    let mut reopened = Editor::new(bytes).unwrap();
    let gengar = reopened.summary(b, s).unwrap();
    assert_eq!(gengar.mon.species, 94);
    assert_eq!(gengar.ability.name.as_deref(), Some("Levitate"));
}

#[test]
fn the_trade_item_is_used_up_and_a_nickname_kept() {
    // Onix holding a Metal Coat.
    let Some((mut ed, b, s)) = with_wild("platinum.sav", "pt", 12, 95) else {
        return;
    };
    let mut e = EditRequest {
        held_item: Some(233),
        nickname: Some("Rocky".into()),
        ..EditRequest::default()
    };
    let offered = ed.preview(b, s, &e).unwrap().evolutions;
    let item = offered[0].uses_item.as_ref().unwrap();
    assert_eq!(item.name.as_deref(), Some("Metal Coat"));
    e.evolve = Some(208);
    let steelix = ed.preview(b, s, &e).unwrap().summary;
    assert_eq!((steelix.mon.species, steelix.held_item.id), (208, 0));
    assert_eq!(steelix.mon.nickname, "Rocky");
    // Another item stays.
    e.held_item = Some(234);
    let steelix = ed.preview(b, s, &e).unwrap().summary;
    assert_eq!(steelix.held_item.id, 234);
}

#[test]
fn a_missing_level_is_refused_in_legal_mode_until_it_is_set() {
    // Starly evolves at level 14.
    let Some((mut ed, b, s)) = with_wild("platinum.sav", "pt", 12, 396) else {
        return;
    };
    let p = ed.preview(b, s, &evolving(397)).unwrap();
    assert_eq!(p.evolutions[0].needs.as_deref(), Some("level 14"));
    assert_eq!(p.legality.status, "illegal");
    assert_eq!(
        ed.apply(b, s, &evolving(397), true),
        Ok(Some("evolving needs level 14".into()))
    );
    let e = EditRequest {
        level: Some(14),
        ..evolving(397)
    };
    assert_eq!(ed.preview(b, s, &e).unwrap().evolutions[0].needs, None);
    assert_eq!(ed.apply(b, s, &e, true), Ok(None));
    // The next stage, and only a real evolution.
    assert_eq!(
        ed.preview(b, s, &evolving(445)).err(),
        Some(err("it can't evolve into that"))
    );
}

#[test]
fn gen5_names_are_used_in_gen5() {
    // Patrat, a species the Gen 4 names don't have.
    let Some((mut ed, b, s)) = with_wild("black.sav", "bw", 21, 504) else {
        return;
    };
    let e = EditRequest {
        level: Some(20),
        ..evolving(505)
    };
    let p = ed.preview(b, s, &e).unwrap();
    assert_eq!(p.summary.mon.nickname, "Watchog");
    assert_eq!(p.legality.status, "legal", "{:?}", p.legality.checks);
    let reset = EditRequest {
        reset_nickname: Some(true),
        ..EditRequest::default()
    };
    let p = ed.preview(b, s, &reset).unwrap();
    assert_eq!(p.summary.mon.nickname, "Patrat");
}

// ---- adding --------------------------------------------------------------------------------------

fn wild(version: u8, species: u16) -> WildAdd {
    WildAdd {
        version,
        species,
        form: 0,
        encounter: None,
        level: None,
        nature: None,
        gender: None,
        shiny: false,
        lead: "none".into(),
        ball: None,
        met_date: "2026-11-11".into(),
        seed: 42,
    }
}

#[test]
fn add_wild_needs_what_the_lead_keeps() {
    let Some(mut ed) = open("gen4_heartgold.sav", "hgss") else {
        return;
    };
    let (b, s) = first_empty_box_slot(&mut ed);
    let mut r = wild(7, 161);
    r.lead = "synchronize".into();
    assert_eq!(
        ed.add_wild(b, s, &r),
        Ok(Some("Synchronize: choose a nature".into()))
    );
    r.lead = "cuteCharm".into();
    assert_eq!(
        ed.add_wild(b, s, &r),
        Ok(Some("Cute Charm: choose a gender".into()))
    );
    r.lead = "synchronize".into();
    r.nature = Some(10);
    assert_eq!(ed.add_wild(b, s, &r), Ok(None));
    assert_eq!(
        ed.summary(b, s).unwrap().nature.name.as_deref(),
        Some("Timid")
    );
    assert!(ed.dirty());
}

#[test]
fn add_refuses_full_and_occupied_slots() {
    let Some(mut ed) = open("gen4_platinum.sav", "pt") else {
        return;
    };
    assert_eq!(
        ed.add_wild(-1, 0, &wild(12, 399)).err(),
        Some(err("the party is full"))
    );
    assert_eq!(
        ed.add_wild(0, 0, &wild(12, 399)).err(),
        Some(err("that slot isn't empty"))
    );
    let (b, s) = first_empty_box_slot(&mut ed);
    let mut bad_date = wild(12, 399);
    bad_date.met_date = "tomorrow".into();
    assert!(ed.add_wild(b, s, &bad_date).is_err());
    assert!(!ed.dirty());
}

#[test]
fn eggs_are_gen4_only() {
    let egg = |version| EggAdd {
        version,
        species: 393,
        nature: None,
        gender: None,
        shiny: false,
        hatched: false,
        date: "2026-11-11".into(),
        seed: 9,
    };
    if let Some(mut pt) = open("gen4_platinum.sav", "pt") {
        assert!(!pt.egg_species().unwrap().is_empty());
        let (b, s) = first_empty_box_slot(&mut pt);
        assert_eq!(pt.add_egg(b, s, &egg(12)), Ok(None));
        assert!(pt.summary(b, s).unwrap().mon.egg);
    }
    if let Some(mut w2) = open("gen5_white2.sav", "b2w2") {
        assert!(w2.egg_species().unwrap().is_empty());
        let (b, s) = first_empty_box_slot(&mut w2);
        assert!(w2.add_egg(b, s, &egg(22)).unwrap().is_some());
    }
}

// ---- Mystery Gifts ----------------------------------------------------------------------------

#[test]
fn gifts_list_names_what_each_card_gives_and_delivers_once() {
    let Some(mut ed) = open("gen4_platinum.sav", "pt") else {
        return;
    };
    assert_eq!(ed.gift_blobs(), ["gifts4", "events4"]);
    let gifts = ed.gifts().unwrap();
    assert!(
        gifts
            .iter()
            .all(|g| !g.title.is_empty() && !g.gives.is_empty())
    );
    assert!(gifts.iter().any(|g| g.kind == "Item" && g.item != 0));
    let g = gifts
        .iter()
        .find(|g| g.ready && g.species != 0 && g.ot.is_some())
        .expect("a ready Pokémon card");
    let (source, record, gives) = (g.source, g.record, g.gives.clone());
    assert_ne!(gives, "Pokémon", "the species is named, not just the kind");

    assert_eq!(ed.deliver_gift(source, record, "2026-11-11"), Ok(None));
    assert!(ed.dirty());
    let again = ed.deliver_gift(source, record, "2026-11-11").unwrap();
    assert!(matches!(
        again.as_deref(),
        Some("Already received" | "Waiting at the deliveryman")
    ));
    let after = ed.gifts().unwrap();
    let same = after
        .iter()
        .find(|g| g.source == source && g.record == record)
        .unwrap();
    assert!(!same.ready);
}

#[test]
fn gift_delivery_checks_its_inputs() {
    let Some(mut ed) = open("gen5_white2.sav", "b2w2") else {
        return;
    };
    assert_eq!(ed.gift_blobs(), ["gifts5", "events5"]);
    let g = ed
        .gifts()
        .unwrap()
        .into_iter()
        .find(|g| g.ready)
        .expect("a ready card");
    assert_eq!(
        ed.deliver_gift(9, g.record, "2026-11-11").err(),
        Some(err("no such gift"))
    );
    assert_eq!(
        ed.deliver_gift(g.source, g.record, "2026-02-30").err(),
        Some(err("date: no such day"))
    );
    assert!(ed.deliver_gift(g.source, g.record, "someday").is_err());
    assert!(!ed.dirty());
    assert_eq!(ed.deliver_gift(g.source, g.record, "2026-11-11"), Ok(None));
}

// ---- saving --------------------------------------------------------------------------------------

/// Opening a save fetches only `strings` and [`Editor::save_blobs`]; saving must work with
/// nothing else attached (no Pokémon opened, so no legality data).
#[test]
fn saving_needs_only_the_blobs_fetched_on_open() {
    let dir = root().join("data/blobs");
    for (file, kind) in [("gen4_platinum.sav", 4), ("gen5_white2.sav", 5)] {
        let Ok(bytes) = fs::read(root().join("corpus/real/pkhex-avalonia").join(file)) else {
            continue;
        };
        // A fresh thread: an empty blob store.
        let dir = dir.clone();
        let ok = std::thread::spawn(move || {
            let mut ed = Editor::new(bytes).unwrap();
            for name in ed.save_blobs() {
                attach_blob(&name, fs::read(dir.join(format!("{name}.bin"))).ok()?).unwrap();
            }
            assert_eq!(ed.save_blobs().len(), 2, "gen {kind}");
            Some(ed.finalize().is_ok())
        })
        .join()
        .unwrap();
        assert_ne!(ok, Some(false), "{file}");
    }
}

#[test]
fn finalize_refuses_a_save_the_validator_rejects() {
    let path = root().join("sd/saves/Test-Save-White-2.sav");
    let (Some(()), Ok(bytes)) = (attach_all("b2w2"), fs::read(path)) else {
        return;
    };
    let mut ed = Editor::new(bytes).unwrap();
    let why = ed.finalize().unwrap_err().0;
    assert!(why.starts_with("not saved: met location (box "), "{why}");
}

#[test]
fn bag_lists_names_and_edits() {
    for (file, game, pouches) in [
        ("gen4_heartgold.sav", "hgss", 8),
        ("gen5_black.sav", "bw", 5),
    ] {
        let Some(mut ed) = open(file, game) else {
            return;
        };
        let bag = ed.bag();
        assert_eq!(bag.len(), pouches, "{file}");
        assert_eq!(bag[0].name, "Items");
        assert!(
            bag.iter()
                .flat_map(|p| &p.items)
                .all(|i| i.item.name.is_some())
        );
        let before = bag[0].items.len();

        let add = ed.bag_addable(0).unwrap();
        let first = add.first().expect("an item to add");
        assert!(first.name.is_some());
        let id = first.id;
        assert_eq!(ed.bag_add(0, id, 3), Ok(None));
        assert!(ed.dirty());
        let bag = ed.bag();
        let last = bag[0].items.last().unwrap();
        assert_eq!((last.item.id, last.count, last.locked), (id, 3, false));
        assert!(!ed.bag_addable(0).unwrap().iter().any(|n| n.id == id));

        // Refusals come back as text; bad pouches are errors.
        let again = ed.bag_add(0, id, 1).unwrap();
        assert_eq!(again.as_deref(), Some("Already in the pouch"));
        assert!(ed.bag_set_count(0, before, 0).unwrap().is_some());
        assert_eq!(ed.bag_set_count(0, before, 7), Ok(None));
        assert_eq!(ed.bag()[0].items[before].count, 7);
        assert!(ed.bag_addable(99).is_err());

        assert_eq!(ed.bag_remove(0, before), Ok(None));
        assert_eq!(ed.bag()[0].items.len(), before);
    }
}

#[test]
fn bag_refuses_event_items() {
    let Some(mut ed) = open("gen5_white2.sav", "b2w2") else {
        return;
    };
    let key = ed.bag().iter().position(|p| p.name == "Key Items").unwrap();
    assert!(!ed.bag_addable(key).unwrap().iter().any(|n| n.id == 574));
    let why = ed.bag_add(key, 574, 1).unwrap().unwrap();
    assert!(why.contains("Mystery Gift"), "{why}");
}

#[test]
fn unova_link_plans_links_and_enables() {
    let Some(mut ed) = open("gen5_white2.sav", "b2w2") else {
        return;
    };
    let Ok(black) = fs::read(root().join("corpus/real/pkhex-avalonia/gen5_black.sav")) else {
        return;
    };
    assert!(ed.has_unova_link());
    let p = ed.unova_plan(&black).unwrap();
    assert_eq!(p.mode, "memoryLink");
    assert!(p.ready, "{}", p.status);
    assert!(p.trainer.is_some_and(|t| !t.is_empty()));
    assert!(!ed.dirty(), "a plan changes nothing");
    assert_eq!(ed.unova_link(&black, 42), Ok(None));
    assert!(ed.dirty());

    let junk = ed.unova_plan(&[0; 64]).unwrap();
    assert_eq!((junk.mode.as_str(), junk.ready), ("unusable", false));
    assert_eq!(junk.trainer, None);
    assert_eq!(
        ed.unova_link(&[0; 64], 1).unwrap().as_deref(),
        Some("Needs a valid B/W or B2/W2 save")
    );

    let e = ed.unova_enable_plan().unwrap();
    assert_eq!(e.mode, "enableAll");
    if e.ready {
        assert!(!e.keys.is_empty());
        assert_eq!(ed.unova_enable_all(), Ok(None));
    }
    let done = ed.unova_enable_plan().unwrap();
    assert_eq!(
        (done.ready, done.status.as_str()),
        (false, "No new keys to enable")
    );
}

#[test]
fn unova_link_is_for_black2_white2_only() {
    let Some(mut ed) = open("gen5_black.sav", "bw") else {
        return;
    };
    assert!(!ed.has_unova_link());
    assert!(ed.unova_enable_plan().is_err());
    assert!(ed.unova_link(&[0; 64], 1).is_err());
}
