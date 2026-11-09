//! 0.32 piece 5a3: worlds of any hierarchy depth save and load (world text, JSON, XML, the binary form; flat or
//! with prefabs) without recursion, and prefab bookkeeping costs time linear in the world's size (deep prefab
//! children, deep `at` edits, instances nested in instances, long variant chains, wide prefabs, redefinition).
//! Each deep test runs on a thread with a 2 MiB stack, as test threads have.

use brightkiln::collide::Vec2;
use brightkiln::data::{Document, Format, MapOptions, ReadOptions, WriteOptions};
use brightkiln::ecs::{
    propagate_transforms, Entity, FieldDef, FieldKind, GlobalTransform2D, Name, Transform2D, Value, World,
};
use proptest::prelude::*;

/// A chain this deep is far past anything a recursive walk survives on a 2 MiB stack.
const DEEP: usize = 100_000;
/// Indented output grows with the square of the depth, so text and pretty forms are checked at this depth.
const INDENTED: usize = 1_500;

fn small_stack<F: FnOnce() + Send + 'static>(f: F) {
    std::thread::Builder::new().stack_size(2 << 20).spawn(f).unwrap().join().unwrap();
}

fn world() -> World {
    let mut w = World::new();
    w.register_dynamic("Stats", &[FieldDef::new("hp", FieldKind::I32), FieldDef::new("target", FieldKind::Entity)])
        .unwrap();
    w.register_dynamic("Tag", &[FieldDef::new("on", FieldKind::Bool)]).unwrap();
    w
}

/// A chain of `n` entities (built from the bottom up, so each `set_parent` is cheap), each one step right of its
/// parent; every 1000th refers to the root. Returns the root and the deepest entity.
fn chain(w: &mut World, n: usize) -> (Entity, Entity) {
    let stats = w.component_named("Stats").unwrap();
    let deepest = w.spawn();
    let mut top = deepest;
    let mut made = vec![deepest];
    for _ in 1..n {
        let e = w.spawn();
        w.set_parent(top, Some(e), 0).unwrap();
        made.push(e);
        top = e;
    }
    for (i, &e) in made.iter().enumerate() {
        w.insert(e, Transform2D::at(Vec2::new(1.0, 0.0)));
        if i % 1000 == 0 {
            w.insert(e, Name::new(&format!("n{i}")));
            w.add_id(e, stats).unwrap();
            w.set_field(e, stats, 0, &Value::I32(i as i32)).unwrap();
            w.set_field(e, stats, 1, &Value::Entity(top)).unwrap();
        }
    }
    (top, deepest)
}

fn depth_of(w: &World, mut e: Entity) -> usize {
    let mut d = 0;
    while let Some(p) = w.parent(e) {
        d += 1;
        e = p;
    }
    d
}

fn compact(w: &World) -> String {
    w.to_json(&WriteOptions::compact()).unwrap()
}

/// The last entity of the (only) root's descendants: the deepest one in a chain.
fn last_descendant(w: &World) -> Entity {
    let root = w.roots()[0];
    *w.descendants(root).last().unwrap()
}

#[test]
fn deep_chain_through_json() {
    small_stack(|| {
        let mut w = world();
        let (root, deepest) = chain(&mut w, DEEP);
        let json = compact(&w);
        // The default depth limit stops such a document; World::load_json lifts it.
        let err = Document::parse_json(&json).unwrap_err();
        assert!(err.to_string().ends_with("nesting is deeper than the limit of 256"), "{err}");
        let mut back = world();
        let roots = back.load_json(&json).unwrap();
        assert_eq!(roots.len(), 1);
        assert_eq!(compact(&back), json);
        assert_eq!(depth_of(&back, last_descendant(&back)), DEEP - 1);
        // Transforms reach the bottom; destroy takes the whole chain.
        propagate_transforms(&mut back);
        let g = *back.get::<GlobalTransform2D>(last_descendant(&back)).unwrap();
        assert_eq!(g.pos, Vec2::new(DEEP as f32, 0.0));
        assert!(back.destroy(roots[0]));
        assert!(back.is_empty());
        assert_eq!(depth_of(&w, deepest), DEEP - 1);
        assert!(w.destroy(root));
        assert!(w.is_empty());
    });
}

#[test]
fn deep_chain_through_binary_and_files() {
    small_stack(|| {
        let mut w = world();
        chain(&mut w, DEEP);
        let json = compact(&w);
        let doc = w.to_data();
        let flat = w.to_data_flat();
        assert!(doc.same(doc.root(), &flat, flat.root()));
        let bin = doc.to_binary(doc.root(), &WriteOptions::default()).unwrap();
        let read = Document::read_binary(&bin, &World::read_options()).unwrap();
        assert!(read.same(read.root(), &doc, doc.root()));
        let mut back = world();
        back.load_data(&read, read.root(), &MapOptions::strict()).unwrap();
        assert_eq!(compact(&back), json);
        // A document made in code has no depth limit: load_data takes it as it is.
        let mut direct = world();
        direct.load_data(&doc, doc.root(), &MapOptions::default()).unwrap();
        assert_eq!(compact(&direct), json);
        // Files: the default read options stop at the depth limit, World::read_options does not.
        let dir = std::env::temp_dir().join(format!("bk_deep_{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("deep.bkd");
        w.save_data(&path, Format::Binary, &WriteOptions::default()).unwrap();
        let err = world().load_data_file(&path, Format::Binary, &ReadOptions::default()).unwrap_err();
        assert!(err.message.contains("deeper than the limit of 256"), "{err}");
        let mut file = world();
        file.load_data_file(&path, Format::Binary, &World::read_options()).unwrap();
        assert_eq!(compact(&file), json);
        let _ = std::fs::remove_dir_all(&dir);
    });
}

#[test]
fn deep_chain_through_xml() {
    small_stack(|| {
        let mut w = world();
        chain(&mut w, DEEP);
        let json = compact(&w);
        let el = w.to_element().unwrap();
        let flat = w.to_element_flat().unwrap();
        assert!(el.same(el.root(), &flat, flat.root()));
        let xml = el.to_xml(el.root(), &WriteOptions::compact()).unwrap();
        let read = Document::read_xml(xml.as_bytes(), &World::read_options()).unwrap();
        let mut back = world();
        back.load_data(&read, read.root(), &MapOptions::strict()).unwrap();
        assert_eq!(compact(&back), json);
    });
}

#[test]
fn deep_chain_through_text_and_pretty_forms() {
    small_stack(|| {
        let mut w = world();
        chain(&mut w, INDENTED);
        let text = w.to_text();
        assert_eq!(w.to_text_flat(), text);
        let mut back = world();
        back.load_text(&text).unwrap();
        assert_eq!(back.to_text(), text);
        let opts = World::read_options();
        for pretty in [WriteOptions::pretty(), WriteOptions { tabs: true, ..WriteOptions::pretty() }] {
            let json = w.to_json(&pretty).unwrap();
            let mut j = world();
            j.load_json(&json).unwrap();
            assert_eq!(j.to_text(), text);
            let el = w.to_element().unwrap();
            let xml = el.to_xml(el.root(), &pretty).unwrap();
            let d = Document::read_xml(xml.as_bytes(), &opts).unwrap();
            let mut x = world();
            x.load_data(&d, d.root(), &MapOptions::strict()).unwrap();
            assert_eq!(x.to_text(), text);
        }
    });
}

/// World text for a prefab whose root has a chain of `d` children, and an instance that edits the deepest one
/// (`at` by its full path, a changed field and an extra child) and removes nothing else.
fn deep_prefab_text(d: usize) -> String {
    let mut t = String::from("brightkiln-world 2\nprefab #1 \"P\"\n  Stats hp=1 target=#1\n");
    for i in 1..=d {
        t.push_str(&"  ".repeat(i));
        t.push_str(&format!("entity \"c{i}\"\n"));
        t.push_str(&"  ".repeat(i + 1));
        t.push_str(&format!("Stats hp={i} target=#1\n"));
    }
    let path: Vec<String> = (1..=d).map(|i| format!("c{i}")).collect();
    t.push_str(&format!("entity \"I\" from \"P\"\n  at \"{}\"\n    Stats hp=-1\n", path.join("/")));
    t.push_str("    entity \"extra\"\n      Tag on=true\n");
    t
}

fn round_trips(w: &World) {
    let text = w.to_text();
    let mut t = world();
    t.load_text(&text).unwrap();
    assert_eq!(t.to_text(), text);
    let mut j = world();
    j.load_json(&compact(w)).unwrap();
    assert_eq!(j.to_text(), text);
    let doc = w.to_data();
    let bin = doc.to_binary(doc.root(), &WriteOptions::default()).unwrap();
    let read = Document::read_binary(&bin, &World::read_options()).unwrap();
    let mut b = world();
    b.load_data(&read, read.root(), &MapOptions::strict()).unwrap();
    assert_eq!(b.to_text(), text);
    let el = w.to_element().unwrap();
    let xml = el.to_xml(el.root(), &WriteOptions::compact()).unwrap();
    let read = Document::read_xml(xml.as_bytes(), &World::read_options()).unwrap();
    let mut x = world();
    x.load_data(&read, read.root(), &MapOptions::strict()).unwrap();
    assert_eq!(x.to_text(), text);
    let flat = w.to_text_flat();
    let mut f = world();
    f.load_text(&flat).unwrap();
    assert_eq!(f.to_text(), flat);
}

#[test]
fn deep_prefab_children_and_at_edits() {
    small_stack(|| {
        let d = INDENTED;
        let mut w = world();
        let roots = w.load_text(&deep_prefab_text(d)).unwrap();
        let inst = roots[0];
        assert_eq!(w.prefab_of(inst).as_deref(), Some("P"));
        let stats = w.component_named("Stats").unwrap();
        let all = w.descendants(inst);
        let extra = *all.last().unwrap();
        assert_eq!(w.get::<Name>(extra).unwrap().name, "extra");
        let bottom = w.parent(extra).unwrap();
        assert_eq!(depth_of(&w, bottom), d);
        assert_eq!(w.get_field(bottom, stats, 0).unwrap(), Value::I32(-1));
        assert_eq!(w.get_field(bottom, stats, 1).unwrap(), Value::Entity(inst));
        round_trips(&w);

        // A second instance, made in code, edited at the bottom, and the prefab redefined from it.
        let other = w.instantiate("P", None).unwrap();
        let low = *w.descendants(other).last().unwrap();
        w.set_field(low, stats, 0, &Value::I32(500)).unwrap();
        round_trips(&w);
        w.define_prefab("P", other).unwrap();
        // The first instance keeps its own edit; its unchanged fields follow the prefab.
        assert_eq!(w.get_field(bottom, stats, 0).unwrap(), Value::I32(-1));
        let mid = w.descendants(inst)[d / 2];
        assert_eq!(w.get_field(mid, stats, 0).unwrap(), Value::I32(d as i32 / 2 + 1));
        round_trips(&w);

        // Destroying an instance takes its deep children; removing the prefab leaves plain entities.
        assert!(w.destroy(other));
        assert!(w.remove_prefab("P").unwrap());
        assert_eq!(w.prefab_of(inst), None);
        round_trips(&w);
    });
}

#[test]
fn deep_instances_nested_in_instances() {
    small_stack(|| {
        // An instance of a small prefab under each link of a deep chain, each instance edited.
        let mut w = world();
        let stats = w.component_named("Stats").unwrap();
        let seed = w.spawn();
        let kid = w.spawn();
        w.insert(kid, Name::new("kid"));
        w.set_parent(kid, Some(seed), 0).unwrap();
        w.add_id(kid, stats).unwrap();
        w.define_prefab("S", seed).unwrap();
        let mut parent = None;
        for i in 0..INDENTED {
            let e = w.instantiate("S", parent).unwrap();
            let k = w.children(e)[0];
            w.set_field(k, stats, 0, &Value::I32(i as i32)).unwrap();
            parent = Some(k);
        }
        round_trips(&w);
    });
}

#[test]
fn deep_variant_chain() {
    small_stack(|| {
        // Each prefab a variant of the one before, the deepest instanced.
        let k = DEEP;
        let mut t = String::from("brightkiln-world 2\nprefab \"V000000\"\n  Tag on=true\n");
        for i in 1..k {
            t.push_str(&format!("prefab \"V{i:06}\" from \"V{:06}\"\n", i - 1));
            if i == 1000 {
                t.push_str("  Stats hp=1000 target=none\n");
            } else if i % 1000 == 0 {
                t.push_str(&format!("  Stats hp={i}\n"));
            }
        }
        t.push_str(&format!("entity \"last\" from \"V{:06}\"\n", k - 1));
        let mut w = world();
        let roots = w.load_text(&t).unwrap();
        assert_eq!(w.prefab_names().len(), k);
        let stats = w.component_named("Stats").unwrap();
        assert_eq!(w.get_field(roots[0], stats, 0).unwrap(), Value::I32(99_000));
        let text = w.to_text();
        assert_eq!(text, t);
        // Loading the same prefabs again redefines them all (unchanged).
        w.load_text(&text).unwrap();
        assert_eq!(w.roots().len(), 2);
        round_trips(&w);
        // Redefining the base changes every prefab of the chain, and both instances follow.
        w.load_text("brightkiln-world 2\nprefab \"V000000\"\n  Tag on=false\n").unwrap();
        let tag = w.component_named("Tag").unwrap();
        for r in w.roots() {
            assert_eq!(w.get_field(r, tag, 0).unwrap(), Value::Bool(false));
        }
        round_trips(&w);
        // A cycle at the end of a long chain is still found, at its place.
        let cyc = t.replacen("prefab \"V000000\"\n", &format!("prefab \"V000000\" from \"V{:06}\"\n", k - 1), 1);
        let err = world().load_text(&cyc).unwrap_err();
        assert_eq!(err.message, "prefab \"V000000\" uses itself");
    });
}

#[test]
fn deep_errors_keep_their_paths() {
    small_stack(|| {
        let d = 2_000;
        let mut json = String::from(r#"{"format": "brightkiln-world", "version": 1, "entities": ["#);
        for _ in 0..d {
            json.push_str(r#"{"children": ["#);
        }
        json.push_str(r#"{"components": {"Nope": {}}}"#);
        for _ in 0..d {
            json.push_str("]}");
        }
        json.push_str("]}");
        let err = world().load_json(&json).unwrap_err();
        let want = format!("entities[0]{}.components", ".children[0]".repeat(d));
        assert_eq!(err.path, want);
        assert_eq!(err.message, "unknown component Nope");
        let column = json.find("{}").unwrap() as u32 + 1;
        assert_eq!((err.line, err.column), (1, column));
        let err = world().load_json(&json.replacen("Nope", "Tag", 1).replacen("{}", r#"{"on": 3}"#, 1)).unwrap_err();
        assert_eq!(err.path, format!("entities[0]{}.components.Tag.on", ".children[0]".repeat(d)));
    });
}

// ------------------------------------------------------------------ prefabs at full depth

/// Compact JSON, the binary form and compact XML each read back to the same world (compared through compact
/// JSON, whose size is linear in the depth), and the copy read from JSON is returned.
fn compact_round_trips(w: &World) -> World {
    let json = compact(w);
    let mut j = world();
    j.load_json(&json).unwrap();
    assert!(compact(&j) == json, "JSON round trip differs");
    let doc = w.to_data();
    let bin = doc.to_binary(doc.root(), &WriteOptions::default()).unwrap();
    let read = Document::read_binary(&bin, &World::read_options()).unwrap();
    let mut b = world();
    b.load_data(&read, read.root(), &MapOptions::strict()).unwrap();
    assert!(compact(&b) == json, "binary round trip differs");
    let el = w.to_element().unwrap();
    let xml = el.to_xml(el.root(), &WriteOptions::compact()).unwrap();
    let read = Document::read_xml(xml.as_bytes(), &World::read_options()).unwrap();
    let mut x = world();
    x.load_data(&read, read.root(), &MapOptions::strict()).unwrap();
    assert!(compact(&x) == json, "XML round trip differs");
    j
}

#[test]
fn full_depth_prefab_with_at_edits_and_redefinition() {
    small_stack(|| {
        let mut w = world();
        let stats = w.component_named("Stats").unwrap();
        let (root, _) = chain(&mut w, DEEP);
        w.define_prefab("P", root).unwrap();
        assert_eq!(w.prefab_of(root).as_deref(), Some("P"));
        // An instance edited at the very bottom, with an extra child there.
        let inst = w.instantiate("P", None).unwrap();
        let bottom = *w.descendants(inst).last().unwrap();
        assert_eq!(depth_of(&w, bottom), DEEP - 1);
        w.set_field(bottom, stats, 0, &Value::I32(-1)).unwrap();
        let extra = w.spawn();
        w.insert(extra, Name::new("extra"));
        w.set_parent(extra, Some(bottom), usize::MAX).unwrap();
        let json = compact(&w);
        // One `at` edit, written by its full path of DEEP - 1 steps; nothing else of the instance.
        assert_eq!(json.matches("\"at\":").count(), 1);
        let back = compact_round_trips(&w);
        let r = back.roots()[1];
        let b = back.parent(*back.descendants(r).last().unwrap()).unwrap();
        assert_eq!(back.get_field(b, stats, 0).unwrap(), Value::I32(-1));
        assert_eq!(back.prefab_of(r).as_deref(), Some("P"));

        // A second instance changed in the middle and at the bottom; the prefab redefined from it.
        let other = w.instantiate("P", None).unwrap();
        // Index MID of the descendants is the entity chain() made with i = 50 000, so it has Stats.
        const MID: usize = 49_998;
        let od = w.descendants(other);
        w.set_field(od[MID], stats, 0, &Value::I32(777)).unwrap();
        w.set_field(*od.last().unwrap(), stats, 0, &Value::I32(500)).unwrap();
        w.define_prefab("P", other).unwrap();
        let id = w.descendants(inst);
        // The first instance keeps its own edit at the bottom; its unchanged middle follows the prefab.
        assert_eq!(w.get_field(bottom, stats, 0).unwrap(), Value::I32(-1));
        assert_eq!(w.get_field(id[MID], stats, 0).unwrap(), Value::I32(777));
        let rd = w.descendants(root);
        assert_eq!(w.get_field(rd[MID], stats, 0).unwrap(), Value::I32(777));
        assert_eq!(w.get_field(*rd.last().unwrap(), stats, 0).unwrap(), Value::I32(500));
        // Transforms were brought up to date down to the bottom.
        assert_eq!(w.get::<GlobalTransform2D>(bottom).unwrap().pos, Vec2::new(DEEP as f32, 0.0));
        compact_round_trips(&w);

        // Removing a deep prefab child from an instance, then destroying and removing.
        assert!(w.destroy(id[10]));
        let json = compact(&w);
        assert!(json.contains("\"removed\":true"));
        compact_round_trips(&w);
        assert!(w.destroy(other));
        assert!(w.remove_prefab("P").unwrap());
        assert_eq!(w.prefab_of(inst), None);
        compact_round_trips(&w);
    });
}

/// Compact world JSON: prefab "S" (a root with a child "kid" holding Stats), and a chain of `n` instances of it,
/// each under the previous one's kid, kid `i` with hp `i`.
fn nested_instances_json(n: usize) -> String {
    let mut j = String::from(concat!(
        r#"{"format":"brightkiln-world","version":1,"prefabs":{"S":{"children":"#,
        r#"[{"name":"kid","components":{"Stats":{"hp":-5}}}]}},"entities":["#
    ));
    for i in 0..n {
        j.push_str(&format!(r#"{{"prefab":"S","at":{{"kid":{{"components":{{"Stats":{{"hp":{i}}}}}"#));
        if i + 1 < n {
            j.push_str(r#","children":["#);
        }
    }
    for i in (0..n).rev() {
        if i + 1 < n {
            j.push(']');
        }
        j.push_str("}}}");
    }
    j.push_str("]}");
    j
}

#[test]
fn full_depth_instances_nested_in_instances() {
    small_stack(|| {
        let mut w = world();
        let stats = w.component_named("Stats").unwrap();
        let tag = w.component_named("Tag").unwrap();
        let roots = w.load_json(&nested_instances_json(DEEP)).unwrap();
        let top = roots[0];
        assert_eq!(w.descendants(top).len(), 2 * DEEP - 1);
        let last = *w.descendants(top).last().unwrap();
        assert_eq!(w.get::<Name>(last).unwrap().name, "kid");
        assert_eq!(w.get_field(last, stats, 0).unwrap(), Value::I32(DEEP as i32 - 1));
        assert_eq!(depth_of(&w, last), 2 * DEEP - 1);
        compact_round_trips(&w);
        // Redefine S from a fresh instance (hp changed, Tag added on the kid): all DEEP nested instances follow
        // where they hold the old value, and each keeps its own hp.
        let fresh = w.instantiate("S", None).unwrap();
        let kid = w.children(fresh)[0];
        w.add_id(kid, tag).unwrap();
        w.set_field(kid, tag, 0, &Value::Bool(true)).unwrap();
        w.define_prefab("S", fresh).unwrap();
        assert_eq!(w.get_field(last, tag, 0).unwrap(), Value::Bool(true));
        assert_eq!(w.get_field(last, stats, 0).unwrap(), Value::I32(DEEP as i32 - 1));
        assert_eq!(w.prefab_of(top).as_deref(), Some("S"));
        let back = compact_round_trips(&w);
        assert_eq!(back.roots().len(), 2);
    });
}

#[test]
fn wide_prefabs() {
    small_stack(|| {
        // A prefab whose root has WIDE children: most named uniquely, every 7th sharing a name (written by index).
        const WIDE: usize = 50_000;
        let mut t = String::from("brightkiln-world 2\nprefab \"W\"\n");
        for i in 0..WIDE {
            let name = if i % 7 == 0 { "same".to_string() } else { format!("c{i}") };
            t.push_str(&format!("  entity \"{name}\"\n    Stats hp={i} target=none\n"));
        }
        // An instance editing every child (by name or by index), and one removing every other child.
        t.push_str("entity \"I\" from \"W\"\n");
        for i in 0..WIDE {
            let path = if i % 7 == 0 { format!("[{i}]") } else { format!("c{i}") };
            t.push_str(&format!("  at \"{path}\"\n    Stats hp={}\n", -(i as i32) - 1));
        }
        t.push_str("entity \"J\" from \"W\"\n");
        for i in (1..WIDE).step_by(2) {
            let path = if i % 7 == 0 { format!("[{i}]") } else { format!("c{i}") };
            t.push_str(&format!("  - at \"{path}\"\n"));
        }
        let mut w = world();
        let roots = w.load_text(&t).unwrap();
        assert_eq!(w.to_text(), t);
        let stats = w.component_named("Stats").unwrap();
        let ic = w.children(roots[0]);
        assert_eq!(w.get_field(ic[WIDE - 1], stats, 0).unwrap(), Value::I32(-(WIDE as i32)));
        assert_eq!(w.children(roots[1]).len(), WIDE / 2);
        round_trips(&w);
        // Redefine W from a third instance with one child's hp changed and Tag added to another.
        let tag = w.component_named("Tag").unwrap();
        let k = w.instantiate("W", None).unwrap();
        let kc = w.children(k);
        w.set_field(kc[1], stats, 0, &Value::I32(12345)).unwrap();
        w.add_id(kc[2], tag).unwrap();
        w.define_prefab("W", k).unwrap();
        let jc = w.children(roots[1]);
        assert_eq!(jc.len(), WIDE / 2);
        assert_eq!(w.get_field(ic[1], stats, 0).unwrap(), Value::I32(-2));
        assert!(w.has_id(ic[2], tag) && w.has_id(jc[1], tag));
        assert_eq!(w.get_field(jc[0], stats, 0).unwrap(), Value::I32(0));
        round_trips(&w);
        // Repeated names in an `at` path, and an `at` given twice, are still errors.
        let bad = t.replacen("at \"[0]\"", "at \"same\"", 1);
        let err = world().load_text(&bad).unwrap_err();
        assert!(err.message.contains("\"same\" names"), "{}", err.message);
        let bad = t.replacen("at \"c1\"", "at \"c2\"", 1);
        let err = world().load_text(&bad).unwrap_err();
        assert_eq!(err.message, "at \"c2\" is given twice");
    });
}

// ------------------------------------------------------------------ random shapes

/// A random world: a mostly chain-like hierarchy (deeper than the data depth limit allows by default), fields
/// referring across it, and prefabs made from random subtrees with edited instances.
fn random_world(seed: &[(u16, bool, u8)], pick: u16) -> World {
    let mut w = world();
    let stats = w.component_named("Stats").unwrap();
    let tag = w.component_named("Tag").unwrap();
    let mut ents: Vec<Entity> = Vec::new();
    for (i, &(p, follow, look)) in seed.iter().enumerate() {
        let e = w.spawn();
        if look % 3 != 0 {
            let names = ["a", "b", "a", "B/C", "[1]", ""];
            w.insert(e, Name::new(names[look as usize % names.len()]));
        }
        if i > 0 && look % 7 != 0 {
            let parent = if follow { ents[i - 1] } else { ents[p as usize % i] };
            w.set_parent(e, Some(parent), usize::MAX).unwrap();
        }
        if look % 2 == 0 {
            w.add_id(e, stats).unwrap();
            w.set_field(e, stats, 0, &Value::I32(look as i32)).unwrap();
            let target = if i == 0 { e } else { ents[p as usize % i] };
            w.set_field(e, stats, 1, &Value::Entity(target)).unwrap();
        }
        if look % 5 == 0 {
            w.add_id(e, tag).unwrap();
        }
        ents.push(e);
    }
    let root = ents[pick as usize % ents.len()];
    if w.define_prefab("P", root).is_ok() {
        for (k, &(p, _, look)) in seed.iter().enumerate().take(3) {
            let parent = if look % 2 == 0 { None } else { Some(ents[p as usize % ents.len()]).filter(|e| w.alive(*e)) };
            let inst = w.instantiate("P", parent).unwrap();
            let sub = w.descendants(inst);
            if let Some(&x) = sub.get(p as usize % sub.len().max(1)) {
                match k {
                    0 => {
                        let _ = w.add_id(x, stats);
                        let _ = w.set_field(x, stats, 0, &Value::I32(-7));
                    }
                    1 => {
                        w.destroy(x);
                    }
                    _ => {
                        let c = w.spawn();
                        w.set_parent(c, Some(x), 0).unwrap();
                    }
                }
            }
        }
    }
    w
}

fn shape() -> impl Strategy<Value = (Vec<(u16, bool, u8)>, u16)> {
    (prop::collection::vec((any::<u16>(), prop::bool::weighted(0.9), any::<u8>()), 1..320), any::<u16>())
}

fn random_round_trip(seed: &[(u16, bool, u8)], pick: u16) {
    let w = random_world(seed, pick);
    round_trips(&w);
    // Pretty forms read back the same too.
    let text = w.to_text();
    let mut j = world();
    j.load_json(&w.to_json(&WriteOptions::pretty()).unwrap()).unwrap();
    assert_eq!(j.to_text(), text);
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(48))]

    #[test]
    fn random_deep_shapes_round_trip((seed, pick) in shape()) {
        random_round_trip(&seed, pick);
    }
}
