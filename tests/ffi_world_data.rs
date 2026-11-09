//! 0.32 piece 5a2b: prefabs and the world as data through the C API, against the Rust calls: prefab calls and
//! their errors, flat world text, world text error positions, the world written to and read from JSON, XML and the
//! binary form (bytes equal to Rust's), world documents grafted into documents, load errors with positions and
//! paths, files, and deep trees copied without recursion.

use brightkiln::data::{Document, MapOptions, ReadOptions, WriteOptions};
use brightkiln::ecs::{FieldDef, FieldKind, World};
use brightkiln::*;
use proptest::prelude::*;
use std::os::raw::c_char;
use std::ptr::{null, null_mut};

fn s(t: &str) -> (*const c_char, usize) {
    (t.as_ptr() as *const c_char, t.len())
}

fn message() -> String {
    let mut buf = vec![0u8; 512];
    let n = unsafe { bk_last_error_message(buf.as_mut_ptr(), buf.len()) };
    String::from_utf8_lossy(&buf[..n.min(buf.len())]).into_owned()
}

fn grab(f: impl Fn(*mut u8, usize, *mut usize) -> i32) -> Vec<u8> {
    let mut n = 0;
    assert!(f(null_mut(), 0, &mut n) >= 0, "{}", message());
    let mut buf = vec![0u8; n];
    let mut m = 0;
    assert!(f(buf.as_mut_ptr(), n, &mut m) >= 0, "{}", message());
    assert_eq!(m, n);
    buf
}

fn grab_s(f: impl Fn(*mut u8, usize, *mut usize) -> i32) -> String {
    String::from_utf8(grab(f)).unwrap()
}

fn data_err() -> (u32, u32, u64, String, String) {
    let (mut l, mut c, mut o) = (0, 0, 0);
    unsafe { bk_data_error_position(&mut l, &mut c, &mut o) };
    let path = grab_s(|b, cap, n| unsafe { bk_data_error_path(b, cap, n) });
    let text = grab_s(|b, cap, n| unsafe { bk_data_error_text(b, cap, n) });
    (l, c, o, path, text)
}

const FIELDS: [(&str, u32); 4] = [
    ("hp", BK_ECS_FIELD_I32),
    ("speed", BK_ECS_FIELD_F32),
    ("target", BK_ECS_FIELD_ENTITY),
    ("label", BK_ECS_FIELD_TEXT),
];

fn rust_world() -> World {
    let mut w = World::new();
    let kind = |k| match k {
        BK_ECS_FIELD_I32 => FieldKind::I32,
        BK_ECS_FIELD_F32 => FieldKind::F32,
        BK_ECS_FIELD_ENTITY => FieldKind::Entity,
        _ => FieldKind::Text,
    };
    let defs: Vec<FieldDef> = FIELDS.iter().map(|(n, k)| FieldDef::new(n, kind(*k))).collect();
    w.register_dynamic("Stats", &defs).unwrap();
    w.register_dynamic("Tag", &[FieldDef::new("on", FieldKind::Bool)]).unwrap();
    w
}

fn c_world() -> *mut BkEcsWorld {
    let mut w = null_mut();
    assert_eq!(unsafe { bk_ecs_world_new(&mut w) }, BK_OK);
    let field = |n: &'static str, kind| BkEcsFieldDef {
        name: n.as_ptr() as *const c_char,
        name_len: n.len(),
        kind,
        options: null(),
        options_len: 0,
    };
    let defs: Vec<BkEcsFieldDef> = FIELDS.iter().map(|(n, k)| field(n, *k)).collect();
    let mut id = 0;
    let (n, nl) = s("Stats");
    assert_eq!(unsafe { bk_ecs_register(w, n, nl, defs.as_ptr(), defs.len(), &mut id) }, BK_OK, "{}", message());
    let tag = [field("on", BK_ECS_FIELD_BOOL)];
    let (n, nl) = s("Tag");
    assert_eq!(unsafe { bk_ecs_register(w, n, nl, tag.as_ptr(), 1, &mut id) }, BK_OK, "{}", message());
    w
}

fn load_text(w: *mut BkEcsWorld, t: &str) -> Result<Vec<u64>, (i32, String)> {
    let mut roots = [0u64; 64];
    let (mut n, mut line) = (0, 0);
    let (p, l) = s(t);
    match unsafe { bk_ecs_world_load_text(w, p, l, roots.as_mut_ptr(), 64, &mut n, &mut line) } {
        BK_OK => Ok(roots[..n].to_vec()),
        e => Err((e, message())),
    }
}

fn text_of(w: *mut BkEcsWorld) -> String {
    grab_s(|b, cap, n| unsafe { bk_ecs_world_to_text(w, b, cap, n) })
}

const SHIP: &str = "brightkiln-world 2
prefab #1 \"Ship\"
  Stats hp=10 speed=2 target=#1 label=\"ship\"
  entity #2 \"Gun\"
    Stats hp=3 target=#1
  entity \"Light\"
    Tag on=true
entity #1 \"Player\" from \"Ship\"
  Stats speed=2.5
  at \"Gun\" \"Big gun\"
    Stats hp=5 target=#1
    entity \"Scope\"
  - at \"Light\"
  entity \"Extra\"
    Tag on=false
";

fn ship() -> (*mut BkEcsWorld, World) {
    let w = c_world();
    load_text(w, SHIP).unwrap();
    let mut r = rust_world();
    r.load_text(SHIP).unwrap();
    (w, r)
}

fn prefab_names(w: *mut BkEcsWorld) -> Vec<String> {
    let mut n = 0;
    assert_eq!(unsafe { bk_ecs_prefab_count(w, &mut n) }, BK_OK);
    (0..n).map(|i| grab_s(|b, cap, l| unsafe { bk_ecs_prefab_name(w, i, b, cap, l) })).collect()
}

#[test]
fn prefab_calls_match_rust() {
    let (w, mut r) = ship();
    assert_eq!(prefab_names(w), r.prefab_names());
    let mut roots = [0u64; 8];
    let mut n = 0;
    assert_eq!(unsafe { bk_ecs_roots(w, roots.as_mut_ptr(), 8, &mut n) }, BK_OK);
    let p = roots[0];
    let of = grab_s(|b, cap, l| unsafe { bk_ecs_prefab_of(w, p, b, cap, l) });
    assert_eq!(of, "Ship");
    let mut l = 9;
    assert_eq!(unsafe { bk_ecs_prefab_of(w, 0, null_mut(), 0, &mut l) }, 0);
    assert_eq!(l, 0);

    // A second prefab from a plain entity, then an instance of it under the player.
    let mut e = 0;
    assert_eq!(unsafe { bk_ecs_spawn(w, &mut e) }, BK_OK);
    let name = "Crate ✓/[1]";
    let (np, nl) = s(name);
    assert_eq!(unsafe { bk_ecs_prefab_define(w, np, nl, e) }, BK_OK, "{}", message());
    let mut inst = 0;
    assert_eq!(unsafe { bk_ecs_prefab_instantiate(w, np, nl, p, &mut inst) }, BK_OK, "{}", message());
    assert_eq!(grab_s(|b, cap, l| unsafe { bk_ecs_prefab_of(w, inst, b, cap, l) }), name);
    let re = r.spawn();
    r.define_prefab(name, re).unwrap();
    let rp = r.roots()[0];
    r.instantiate(name, Some(rp)).unwrap();
    assert_eq!(prefab_names(w), r.prefab_names());
    assert_eq!(text_of(w), r.to_text());
    assert_eq!(grab_s(|b, cap, l| unsafe { bk_ecs_world_to_text_flat(w, b, cap, l) }), r.to_text_flat());

    // Errors, all BK_ERR_INVALID with Rust's messages.
    let (ep, el) = s("");
    assert_eq!(unsafe { bk_ecs_prefab_define(w, ep, el, e) }, BK_ERR_INVALID);
    assert_eq!(message(), "a prefab name cannot be empty");
    let (xp, xl) = s("x");
    assert_eq!(unsafe { bk_ecs_prefab_instantiate(w, xp, xl, 0, &mut inst) }, BK_ERR_INVALID);
    assert_eq!(message(), "no prefab \"x\"");
    assert_eq!(unsafe { bk_ecs_prefab_define(w, xp, xl, 0) }, BK_ERR_INVALID);
    assert_eq!(message(), "the entity is not alive");
    let mut big = 0;
    assert_eq!(unsafe { bk_ecs_spawn(w, &mut big) }, BK_OK);
    let mut sub = 0;
    let (sp, sl) = s("Ship");
    assert_eq!(unsafe { bk_ecs_prefab_instantiate(w, sp, sl, big, &mut sub) }, BK_OK);
    let (bp, bl) = s("Big");
    assert_eq!(unsafe { bk_ecs_prefab_define(w, bp, bl, big) }, BK_OK, "{}", message());
    assert_eq!(unsafe { bk_ecs_prefab_remove(w, sp, sl) }, BK_ERR_INVALID);
    assert_eq!(message(), "prefab \"Ship\" is used by prefab \"Big\"");
    let mut k = 0;
    assert_eq!(unsafe { bk_ecs_prefab_name(w, 7, null_mut(), 0, &mut k) }, BK_ERR_INVALID);
    assert_eq!(message(), "no prefab at index 7 (the world has 3 prefabs)");

    // unlink and remove give 1/0.
    assert_eq!(unsafe { bk_ecs_prefab_unlink(w, inst) }, 1);
    assert_eq!(unsafe { bk_ecs_prefab_unlink(w, inst) }, 0);
    assert_eq!(unsafe { bk_ecs_prefab_remove(w, bp, bl) }, 1);
    assert_eq!(unsafe { bk_ecs_prefab_remove(w, bp, bl) }, 0);
    assert_eq!(unsafe { bk_ecs_prefab_remove(w, xp, xl) }, 0);
    assert_eq!(prefab_names(w), vec!["Crate ✓/[1]".to_string(), "Ship".to_string()]);
    unsafe { bk_ecs_world_free(w) };
}

#[test]
fn world_text_error_positions() {
    let w = c_world();
    let bad = [
        "brightkiln-world 1\nentity \"A\"\n  Stats hp=x\n",
        "brightkiln-world 3\n",
        "nope\n",
        "brightkiln-world 2\nentity \"A\" from \"Q\"\n",
        "brightkiln-world 1\n  entity\n",
    ];
    for t in bad {
        let want = rust_world().load_text(t).unwrap_err();
        let (code, msg) = load_text(w, t).unwrap_err();
        assert_eq!((code, msg.as_str()), (BK_ERR_INVALID, want.to_string().as_str()));
        let (mut l, mut c) = (0, 0);
        assert_eq!(unsafe { bk_ecs_world_text_error_position(&mut l, &mut c) }, 1);
        assert_eq!((l as usize, c as usize), (want.line, want.column), "{t}");
        assert_eq!(unsafe { bk_ecs_world_text_error_position(null_mut(), null_mut()) }, 1);
    }
    // A good load, a prefab call or an IO failure clears it.
    load_text(w, "brightkiln-world 1\n").unwrap();
    let (mut l, mut c) = (5, 5);
    assert_eq!(unsafe { bk_ecs_world_text_error_position(&mut l, &mut c) }, 0);
    assert_eq!((l, c), (0, 0));
    load_text(w, "nope\n").unwrap_err();
    let (xp, xl) = s("x");
    assert_eq!(unsafe { bk_ecs_prefab_remove(w, xp, xl) }, 0);
    let mut inst = 0;
    assert_eq!(unsafe { bk_ecs_prefab_instantiate(w, xp, xl, 0, &mut inst) }, BK_ERR_INVALID);
    assert_eq!(unsafe { bk_ecs_world_text_error_position(&mut l, &mut c) }, 0);
    load_text(w, "nope\n").unwrap_err();
    let (pp, pl) = s("/no/such/dir/w.txt");
    let (mut n, mut line) = (0, 0);
    assert_eq!(unsafe { bk_ecs_world_load(w, pp, pl, null_mut(), 0, &mut n, &mut line) }, BK_ERR_IO);
    assert_eq!(unsafe { bk_ecs_world_text_error_position(&mut l, &mut c) }, 0);
    unsafe { bk_ecs_world_free(w) };
}

const FORMATS: [u32; 3] = [BK_DATA_JSON, BK_DATA_XML, BK_DATA_BINARY];

fn opts() -> BkDataOptions {
    let mut o = std::mem::MaybeUninit::<BkDataOptions>::uninit();
    assert_eq!(unsafe { bk_data_options_default(o.as_mut_ptr()) }, BK_OK);
    unsafe { o.assume_init() }
}

/// What Rust writes for the world in `format` (pretty with `indent` > 0).
fn rust_bytes(r: &World, format: u32, flat: bool, indent: usize) -> Vec<u8> {
    let wo = WriteOptions { indent, ..Default::default() };
    match format {
        BK_DATA_XML => {
            let d = if flat { r.to_element_flat() } else { r.to_element() }.unwrap();
            d.to_xml(d.root(), &wo).unwrap().into_bytes()
        }
        f => {
            let d = if flat { r.to_data_flat() } else { r.to_data() };
            if f == BK_DATA_JSON {
                d.to_json(d.root(), &wo).unwrap().into_bytes()
            } else {
                d.to_binary(d.root(), &wo).unwrap()
            }
        }
    }
}

fn c_bytes(w: *mut BkEcsWorld, format: u32, flat: u8, o: &BkDataOptions) -> Vec<u8> {
    grab(|b, cap, n| unsafe { bk_ecs_world_write_data(w, format, flat, o, b, cap, n) })
}

fn read_into(format: u32, bytes: &[u8]) -> Result<*mut BkEcsWorld, (i32, String)> {
    let w = c_world();
    let mut roots = [0u64; 16];
    let mut n = 0;
    let r = unsafe {
        bk_ecs_world_read_data(w, format, bytes.as_ptr(), bytes.len(), null(), null(), roots.as_mut_ptr(), 16, &mut n)
    };
    if r != BK_OK {
        let m = message();
        unsafe { bk_ecs_world_free(w) };
        return Err((r, m));
    }
    Ok(w)
}

#[test]
fn world_data_round_trips_and_matches_rust() {
    let (w, r) = ship();
    let text = text_of(w);
    for f in FORMATS {
        for flat in [0u8, 1] {
            for indent in [0, 2] {
                let mut o = opts();
                o.indent = indent as u32;
                let got = c_bytes(w, f, flat, &o);
                assert_eq!(got, rust_bytes(&r, f, flat == 1, indent), "format {f} flat {flat} indent {indent}");
                let w2 = read_into(f, &got).unwrap_or_else(|e| panic!("{e:?}"));
                let back = text_of(w2);
                if flat == 0 {
                    assert_eq!(back, text, "format {f}");
                } else {
                    assert_eq!(back, r.to_text_flat(), "format {f}");
                }
                unsafe { bk_ecs_world_free(w2) };
            }
        }
    }
    unsafe { bk_ecs_world_free(w) };
}

#[test]
fn world_to_data_grafts_into_documents() {
    let (w, _) = ship();
    for f in FORMATS {
        let mut d = null_mut();
        assert_eq!(unsafe { bk_data_doc_new(&mut d) }, BK_OK);
        let mut root = 0;
        assert_eq!(unsafe { bk_ecs_world_to_data(w, f, 0, d, 0, null(), 0, &mut root) }, BK_OK, "{}", message());
        assert_eq!(root, 1);
        // Written through the document: the same bytes as bk_ecs_world_write_data.
        let o = opts();
        let via = grab(|b, cap, n| unsafe { bk_data_write(d, root, f, &o, b, cap, n) });
        assert_eq!(via, c_bytes(w, f, 0, &o));
        // Positions are kept from the world document (line 0, made in code).
        let mut p = BkDataPos { line: 9, column: 9, offset: 9 };
        assert_eq!(unsafe { bk_data_node_pos(d, root, &mut p) }, BK_OK);
        assert_eq!(p.line, 0);

        // Under a key of an object, twice: the second replaces the first in place (same id).
        let obj = r#"{"save": 1, "world": null}"#;
        let mut d2 = null_mut();
        assert_eq!(unsafe { bk_data_parse(BK_DATA_JSON, obj.as_ptr(), obj.len(), null(), &mut d2) }, BK_OK);
        let (kp, kl) = s("world");
        let (mut a, mut b) = (0, 0);
        assert_eq!(unsafe { bk_ecs_world_to_data(w, f, 1, d2, 1, kp, kl, &mut a) }, BK_OK, "{}", message());
        assert_eq!(unsafe { bk_ecs_world_to_data(w, f, 0, d2, 1, kp, kl, &mut b) }, BK_OK, "{}", message());
        assert_eq!(a, b);
        assert_eq!(unsafe { bk_data_same(d, root, d2, b) }, 1);

        // Loaded back from that node into a new world.
        let w2 = c_world();
        let mut roots = [0u64; 8];
        let mut n = 0;
        let rc = unsafe { bk_ecs_world_load_data(w2, d2, b, null(), roots.as_mut_ptr(), 8, &mut n) };
        assert_eq!(rc, BK_OK, "{}", message());
        assert_eq!(n, 1);
        assert_eq!(text_of(w2), text_of(w));
        unsafe {
            bk_ecs_world_free(w2);
            bk_data_doc_free(d);
            bk_data_doc_free(d2);
        }
    }
    // A key with parent 0, and CSV, are refused.
    let mut d = null_mut();
    assert_eq!(unsafe { bk_data_doc_new(&mut d) }, BK_OK);
    let (kp, kl) = s("k");
    let mut n = 0;
    assert_eq!(unsafe { bk_ecs_world_to_data(w, BK_DATA_JSON, 0, d, 0, kp, kl, &mut n) }, BK_ERR_INVALID);
    assert_eq!(message(), "the root has no key: pass a null key with parent 0");
    assert_eq!(unsafe { bk_ecs_world_to_data(w, BK_DATA_CSV, 0, d, 0, null(), 0, &mut n) }, BK_ERR_INVALID);
    assert_eq!(message(), "a world cannot be written as CSV");
    assert_eq!(data_err().4, "a world cannot be written as CSV");
    assert_eq!(unsafe { bk_ecs_world_to_data(w, 9, 0, d, 0, null(), 0, &mut n) }, BK_ERR_INVALID);
    assert_eq!(unsafe { bk_ecs_world_to_data(w, BK_DATA_JSON, 2, d, 0, null(), 0, &mut n) }, BK_ERR_INVALID);
    assert_eq!(message(), "flat must be 0 or 1, not 2");
    assert_eq!(unsafe { bk_ecs_world_to_data(w, BK_DATA_JSON, 0, null_mut(), 0, null(), 0, &mut n) }, BK_ERR_NULL);
    let mut buf = [0u8; 4];
    let mut l = 0;
    let rc = unsafe { bk_ecs_world_write_data(w, BK_DATA_CSV, 0, null(), buf.as_mut_ptr(), 4, &mut l) };
    assert_eq!(rc, BK_ERR_INVALID);
    let mut roots = [0u64; 4];
    let rc = unsafe {
        bk_ecs_world_read_data(w, BK_DATA_CSV, buf.as_ptr(), 0, null(), null(), roots.as_mut_ptr(), 4, &mut l)
    };
    assert_eq!((rc, message().as_str()), (BK_ERR_INVALID, "a world cannot be read from CSV"));
    unsafe {
        bk_data_doc_free(d);
        bk_ecs_world_free(w);
    }
}

/// Load errors: BK_ERR_DECODE with Rust's message, position and path; nothing is added.
#[test]
fn load_errors_match_rust() {
    let cases: &[(u32, &str)] = &[
        (BK_DATA_JSON, r#"{"format": "brightkiln-world", "version": 1, "entites": []}"#),
        (BK_DATA_JSON, r#"{"format": "brightkiln-world", "version": 2}"#),
        (BK_DATA_JSON, r#"{"format": "x", "version": 1}"#),
        (
            BK_DATA_JSON,
            r#"{"format": "brightkiln-world", "version": 1, "entities": [{"components": {"Stats": {"hp": "x"}}}]}"#,
        ),
        (
            BK_DATA_JSON,
            r#"{"format": "brightkiln-world", "version": 1, "entities": [{"components": {"Stats": {"hpp": 1}}}]}"#,
        ),
        (
            BK_DATA_JSON,
            r#"{"format": "brightkiln-world", "version": 1, "entities": [{"components": {"Stats": {"target": 7}}}]}"#,
        ),
        (BK_DATA_JSON, r#"{"format": "brightkiln-world", "version": 1, "entities": [{"prefab": "Ship"}]}"#),
        (BK_DATA_JSON, r#"{"format": "brightkiln-world", "version": 1, "entities": [{"components": {"Nope": {}}}]}"#),
        (BK_DATA_JSON, r#"{"format": "brightkiln-world", "version": 1, "prefabs": {"P": {"prefab": "P"}}}"#),
        (BK_DATA_JSON, r#"{"format": "brightkiln-world", "version": 1, "entities": [{"id": 1}, {"id": 1}]}"#),
        (BK_DATA_JSON, "[1, 2"),
        (BK_DATA_JSON, "[]"),
        (BK_DATA_XML, r#"<world format="brightkiln-world" version="1"><entity size="2"/></world>"#),
        (BK_DATA_XML, r#"<world format="brightkiln-world" version="1"><entity><Stats hp="x"/></entity></world>"#),
        (BK_DATA_XML, r#"<w format="brightkiln-world" version="1"/>"#),
        (BK_DATA_XML, r#"<world format="brightkiln-world" version="1"><thing/></world>"#),
        (BK_DATA_BINARY, "BKDT\u{1}"),
    ];
    let mut bad = Vec::new();
    for (f, t) in cases {
        let ro = ReadOptions::default();
        let want = match *f {
            BK_DATA_JSON => Document::read_json(t.as_bytes(), &ro),
            BK_DATA_XML => Document::read_xml(t.as_bytes(), &ro),
            _ => Document::read_binary(t.as_bytes(), &ro),
        }
        .and_then(|d| rust_world().load_data(&d, d.root(), &MapOptions::strict()).map(|_| ()))
        .unwrap_err();
        let got = read_into(*f, t.as_bytes());
        let want_t = (BK_ERR_DECODE, want.to_string());
        match got {
            Ok(_) => bad.push(format!("{t}: loaded, want {}", want_t.1)),
            Err(e) if e != want_t => bad.push(format!("{t}: got {e:?}, want {want_t:?}")),
            Err(_) => {
                let (l, c, o, path, text) = data_err();
                if (l, c, o, path.as_str(), text.as_str())
                    != (want.line, want.column, want.offset, want.path.as_str(), want.message.as_str())
                {
                    bad.push(format!("{t}: position/path/text {:?}", (l, c, o, path, text)));
                }
            }
        }
    }
    assert!(bad.is_empty(), "{}", bad.join("\n"));
}

#[test]
fn map_options_and_files() {
    let unknown =
        r#"{"format": "brightkiln-world", "version": 1, "entities": [{"components": {"Stats": {"hpp": 1}}}]}"#;
    // read_data with null map options is strict; with ignore it loads.
    assert!(read_into(BK_DATA_JSON, unknown.as_bytes()).is_err());
    let w = c_world();
    let mo = BkDataMapOptions { unknown_fields: BK_DATA_UNKNOWN_IGNORE, from_text: 0 };
    let mut roots = [0u64; 4];
    let mut n = 0;
    let b = unknown.as_bytes();
    let rc = unsafe {
        bk_ecs_world_read_data(w, BK_DATA_JSON, b.as_ptr(), b.len(), null(), &mo, roots.as_mut_ptr(), 4, &mut n)
    };
    assert_eq!((rc, n), (BK_OK, 1), "{}", message());
    // load_data with null map options ignores unknown fields; strict refuses them.
    let mut d = null_mut();
    assert_eq!(unsafe { bk_data_parse(BK_DATA_JSON, b.as_ptr(), b.len(), null(), &mut d) }, BK_OK);
    assert_eq!(unsafe { bk_ecs_world_load_data(w, d, 1, null(), roots.as_mut_ptr(), 4, &mut n) }, BK_OK);
    let strict = BkDataMapOptions { unknown_fields: BK_DATA_UNKNOWN_ERROR, from_text: 0 };
    assert_eq!(unsafe { bk_ecs_world_load_data(w, d, 1, &strict, roots.as_mut_ptr(), 4, &mut n) }, BK_ERR_DECODE);
    assert_eq!(message(), "line 1, column 92: entities[0].components.Stats: unknown field \"hpp\"");
    let odd = BkDataMapOptions { unknown_fields: 5, from_text: 0 };
    assert_eq!(unsafe { bk_ecs_world_load_data(w, d, 1, &odd, roots.as_mut_ptr(), 4, &mut n) }, BK_ERR_INVALID);
    assert_eq!(message(), "unknown_fields must be a BK_DATA_UNKNOWN_* value, not 5");
    assert_eq!(unsafe { bk_ecs_world_load_data(w, d, 99, null(), roots.as_mut_ptr(), 4, &mut n) }, BK_ERR_INVALID);
    // A short roots array still loads; the count is the full one.
    assert_eq!(unsafe { bk_ecs_world_load_data(w, d, 1, null(), null_mut(), 0, &mut n) }, BK_OK);
    assert_eq!(n, 1);
    unsafe {
        bk_data_doc_free(d);
        bk_ecs_world_free(w);
    }

    // Files in every format.
    let (w, _) = ship();
    let dir = std::env::temp_dir().join(format!("bk_world_data_{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    for (f, ext) in [(BK_DATA_JSON, "json"), (BK_DATA_XML, "xml"), (BK_DATA_BINARY, "bin")] {
        let p = dir.join(format!("w.{ext}"));
        let ps = p.to_str().unwrap();
        let (pp, pl) = s(ps);
        let o = opts();
        assert_eq!(unsafe { bk_ecs_world_save_data(w, f, 0, pp, pl, &o) }, BK_OK, "{}", message());
        assert_eq!(std::fs::read(&p).unwrap(), c_bytes(w, f, 0, &o));
        let w2 = c_world();
        let rc = unsafe { bk_ecs_world_load_data_file(w2, f, pp, pl, null(), null(), roots.as_mut_ptr(), 4, &mut n) };
        assert_eq!(rc, BK_OK, "{}", message());
        assert_eq!(text_of(w2), text_of(w));
        unsafe { bk_ecs_world_free(w2) };
    }
    let missing = dir.join("none.json");
    let (pp, pl) = s(missing.to_str().unwrap());
    let rc = unsafe { bk_ecs_world_load_data_file(w, BK_DATA_JSON, pp, pl, null(), null(), null_mut(), 0, &mut n) };
    assert_eq!(rc, BK_ERR_IO);
    assert!(message().starts_with("could not read "), "{}", message());
    let (bp, bl) = s("/no/such/dir/w.json");
    assert_eq!(unsafe { bk_ecs_world_save_data(w, BK_DATA_JSON, 0, bp, bl, null()) }, BK_ERR_IO);
    assert!(message().starts_with("could not write /no/such/dir/w.json"), "{}", message());
    std::fs::remove_dir_all(&dir).unwrap();
    unsafe { bk_ecs_world_free(w) };
}

fn nested_json(depth: usize) -> String {
    format!("{}1{}", "[".repeat(depth), "]".repeat(depth))
}

#[test]
fn deep_trees_copy_without_recursion() {
    let mut o = opts();
    o.max_depth = 0;
    let t = nested_json(3000);
    let mut src = null_mut();
    assert_eq!(unsafe { bk_data_parse(BK_DATA_JSON, t.as_ptr(), t.len(), &o, &mut src) }, BK_OK, "{}", message());
    let mut dst = null_mut();
    assert_eq!(unsafe { bk_data_doc_new(&mut dst) }, BK_OK);
    let mut n = 0;
    assert_eq!(unsafe { bk_data_add_copy(dst, 0, null(), 0, src, 1, &mut n) }, BK_OK, "{}", message());
    assert_eq!(unsafe { bk_data_same(src, 1, dst, n) }, 1);
    // Into itself: a copy of the root under its own first array.
    let mut first = 0;
    assert_eq!(unsafe { bk_data_node_child(src, 1, 0, &mut first) }, BK_OK);
    let mut m = 0;
    assert_eq!(unsafe { bk_data_add_copy(src, first, null(), 0, src, 1, &mut m) }, BK_OK, "{}", message());
    assert_eq!(unsafe { bk_data_same(dst, n, src, m) }, 1);
    unsafe {
        bk_data_doc_free(src);
        bk_data_doc_free(dst);
    }

    // A hierarchy 400 entities deep (over 800 data levels) goes into a document; loading one that deep is left to
    // the depth limit (world loading recurses over the hierarchy).
    let w = c_world();
    let mut parent = 0;
    for _ in 0..400 {
        let mut e = 0;
        assert_eq!(unsafe { bk_ecs_spawn(w, &mut e) }, BK_OK);
        if parent != 0 {
            assert_eq!(unsafe { bk_ecs_set_parent(w, e, parent, usize::MAX) }, BK_OK);
        }
        parent = e;
    }
    let mut d = null_mut();
    assert_eq!(unsafe { bk_data_doc_new(&mut d) }, BK_OK);
    assert_eq!(unsafe { bk_ecs_world_to_data(w, BK_DATA_JSON, 0, d, 0, null(), 0, &mut n) }, BK_OK, "{}", message());
    let bytes = c_bytes(w, BK_DATA_JSON, 0, &o);
    let mut back = null_mut();
    assert_eq!(unsafe { bk_data_parse(BK_DATA_JSON, bytes.as_ptr(), bytes.len(), &o, &mut back) }, BK_OK);
    assert_eq!(unsafe { bk_data_same(d, n, back, 1) }, 1);
    unsafe {
        bk_data_doc_free(d);
        bk_data_doc_free(back);
        bk_ecs_world_free(w);
    }
}

fn arb_world_text() -> impl Strategy<Value = String> {
    let ent = (proptest::option::of("[A-Za-z /\\[\\]1-9]{0,6}"), any::<i32>(), any::<bool>(), 0usize..3);
    (proptest::collection::vec(ent, 1..8), any::<bool>()).prop_map(|(ents, use_prefab)| {
        let q = |n: &str| format!("\"{}\"", n.replace('\\', "\\\\").replace('"', "\\\""));
        let mut t = String::from(if use_prefab {
            "brightkiln-world 2\nprefab \"P\"\n  Tag on=true\n"
        } else {
            "brightkiln-world 1\n"
        });
        let mut depth = 0usize;
        for (i, (name, hp, on, d)) in ents.iter().enumerate() {
            depth = if i == 0 { 0 } else { (*d).min(depth + 1) };
            let ind = "  ".repeat(depth);
            let nm = name.as_deref().map(|n| format!(" {}", q(n))).unwrap_or_default();
            let from = if use_prefab && i % 3 == 0 { " from \"P\"" } else { "" };
            t += &format!("{ind}entity{nm}{from}\n{ind}  Stats hp={hp} label={}\n", q(&format!("e{i}")));
            if *on {
                t += &format!("{ind}  Tag on=false\n");
            }
        }
        t
    })
}

fn check_random_world(t: &str) -> Result<(), TestCaseError> {
    let w = c_world();
    let mut r = rust_world();
    let rr = r.load_text(t);
    let cr = load_text(w, t);
    prop_assert_eq!(rr.is_ok(), cr.is_ok());
    if rr.is_ok() {
        let text = text_of(w);
        for f in FORMATS {
            let got = c_bytes(w, f, 0, &opts());
            prop_assert_eq!(&got, &rust_bytes(&r, f, false, 0));
            let w2 = read_into(f, &got).map_err(|e| TestCaseError::fail(format!("{e:?}")))?;
            prop_assert_eq!(text_of(w2), text.clone());
            unsafe { bk_ecs_world_free(w2) };
        }
    }
    unsafe { bk_ecs_world_free(w) };
    Ok(())
}

proptest! {
    #[test]
    fn random_worlds_match_rust_in_every_format(t in arb_world_text()) {
        check_random_world(&t)?;
    }
}
