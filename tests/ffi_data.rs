//! The data C API against the Rust one: documents read, navigated, built and written through C match Rust;
//! streaming readers fed in pieces give the same events as fed whole, and their events written back give the same
//! bytes; documents come one per value (one per row for CSV); writers check their order; components go to and from
//! data through entity maps; and every call checks its handles, ids and values, also on hostile input.

use brightkiln::data::{Document, ReadOptions, Value, WriteOptions};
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

/// Calls a text-out function twice (length, then bytes).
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

fn opts() -> BkDataOptions {
    let mut o = std::mem::MaybeUninit::<BkDataOptions>::uninit();
    assert_eq!(unsafe { bk_data_options_default(o.as_mut_ptr()) }, BK_OK);
    unsafe { o.assume_init() }
}

fn try_parse(format: u32, input: &[u8], o: Option<&BkDataOptions>) -> Result<*mut BkDataDoc, i32> {
    let mut d = null_mut();
    let op = o.map_or(null(), |o| o as *const _);
    match unsafe { bk_data_parse(format, input.as_ptr(), input.len(), op, &mut d) } {
        BK_OK => Ok(d),
        e => Err(e),
    }
}

fn parse(format: u32, input: &str) -> *mut BkDataDoc {
    try_parse(format, input.as_bytes(), None).unwrap_or_else(|_| panic!("{}", message()))
}

fn new_doc() -> *mut BkDataDoc {
    let mut d = null_mut();
    assert_eq!(unsafe { bk_data_doc_new(&mut d) }, BK_OK);
    d
}

fn root(d: *const BkDataDoc) -> u32 {
    let mut r = 0;
    assert_eq!(unsafe { bk_data_root(d, &mut r) }, BK_OK);
    r
}

fn kind(d: *const BkDataDoc, n: u32) -> u32 {
    let mut k = 99;
    assert_eq!(unsafe { bk_data_node_kind(d, n, &mut k) }, BK_OK, "{}", message());
    k
}

fn len(d: *const BkDataDoc, n: u32) -> usize {
    let mut l = 0;
    assert_eq!(unsafe { bk_data_node_len(d, n, &mut l) }, BK_OK);
    l
}

fn child(d: *const BkDataDoc, n: u32, i: usize) -> u32 {
    let mut c = 0;
    assert_eq!(unsafe { bk_data_node_child(d, n, i, &mut c) }, BK_OK, "{}", message());
    c
}

fn find(d: *const BkDataDoc, n: u32, key: &str) -> u32 {
    let (k, kl) = s(key);
    let mut c = 0;
    let r = unsafe { bk_data_object_find(d, n, k, kl, &mut c) };
    assert!(r == 0 || r == 1, "{}", message());
    c
}

fn get(d: *const BkDataDoc, n: u32) -> BkDataValue {
    let mut v = val(BK_DATA_K_NULL);
    assert_eq!(unsafe { bk_data_node_get(d, n, &mut v) }, BK_OK, "{}", message());
    v
}

fn node_text(d: *const BkDataDoc, n: u32) -> Vec<u8> {
    grab(|b, c, l| unsafe { bk_data_node_text(d, n, b, c, l) })
}

fn write(d: *const BkDataDoc, n: u32, format: u32, o: Option<&BkDataOptions>) -> Vec<u8> {
    let op = o.map_or(null(), |o| o as *const _);
    grab(|b, c, l| unsafe { bk_data_write(d, n, format, op, b, c, l) })
}

fn val(kind: u32) -> BkDataValue {
    BkDataValue { kind, b: 0, i: 0, f: 0.0, text: null(), text_len: 0, name: null(), name_len: 0 }
}

fn sval(kind: u32, t: &str) -> BkDataValue {
    let (p, l) = s(t);
    BkDataValue { text: p, text_len: l, ..val(kind) }
}

fn add(d: *mut BkDataDoc, parent: u32, key: Option<&str>, v: &BkDataValue) -> u32 {
    let (k, kl) = key.map_or((null(), 0), s);
    let mut id = 0;
    assert_eq!(unsafe { bk_data_add(d, parent, k, kl, v, &mut id) }, BK_OK, "{}", message());
    id
}

fn free(d: *mut BkDataDoc) {
    assert_eq!(unsafe { bk_data_doc_free(d) }, BK_OK);
}

fn error_position() -> Option<(u32, u32, u64)> {
    let (mut l, mut c, mut o) = (0, 0, 0);
    (unsafe { bk_data_error_position(&mut l, &mut c, &mut o) } == 1).then_some((l, c, o))
}

#[test]
fn options_default_mirror_rust_and_are_checked() {
    let o = opts();
    assert_eq!((o.max_depth, o.max_string, o.max_nodes, o.max_input), (256, 64 << 20, 0, 0));
    assert_eq!((o.duplicates, o.multiple, o.xml_comments, o.xml_trim), (BK_DATA_DUP_ERROR, 0, 1, 0));
    assert_eq!((o.csv.separator, o.csv.quote, o.csv.skip_blank, o.csv.comment), (',' as u32, '"' as u32, 1, 0));
    assert_eq!((o.indent, o.checksum, o.binary_positions, o.non_finite), (0, 1, 0, BK_DATA_NONFINITE_ERROR));
    let mut bad = o;
    bad.tabs = 2;
    assert_eq!(try_parse(BK_DATA_JSON, b"1", Some(&bad)), Err(BK_ERR_INVALID));
    assert_eq!(message(), "tabs must be 0 or 1, not 2");
    let mut bad = o;
    bad.csv.separator = 0xD800;
    assert_eq!(try_parse(BK_DATA_JSON, b"1", Some(&bad)), Err(BK_ERR_INVALID));
    assert_eq!(try_parse(7, b"1", None), Err(BK_ERR_INVALID));
    // Limits: depth 2 refuses a third level; 0 means none.
    let mut lim = o;
    lim.max_depth = 2;
    assert_eq!(try_parse(BK_DATA_JSON, b"[[[1]]]", Some(&lim)), Err(BK_ERR_DECODE));
    lim.max_depth = 0;
    free(
        try_parse(BK_DATA_JSON, &[b'['; 300].iter().chain([b']'; 300].iter()).copied().collect::<Vec<_>>(), Some(&lim))
            .unwrap(),
    );
}

#[test]
fn json_navigation_matches_rust() {
    let text = r#"{"name": "Ship", "hp": 100, "pos": [1.5, -2], "id": 18446744073709551616, "ok": true, "n": null}"#;
    let d = parse(BK_DATA_JSON, text);
    let r = root(d);
    assert_eq!(kind(d, r), BK_DATA_K_OBJECT);
    assert_eq!(len(d, r), 6);
    assert_eq!(grab_s(|b, c, l| unsafe { bk_data_node_key(d, r, 2, b, c, l) }), "pos");
    let hp = find(d, r, "hp");
    let v = get(d, hp);
    assert_eq!((v.kind, v.i, v.f), (BK_DATA_K_INT, 100, 100.0));
    assert!(v.text.is_null());
    let name = find(d, r, "name");
    assert_eq!(get(d, name).text_len, 4);
    assert_eq!(node_text(d, name), b"Ship");
    let id = find(d, r, "id");
    assert_eq!(kind(d, id), BK_DATA_K_BIGNUM);
    assert_eq!(node_text(d, id), b"18446744073709551616");
    assert_eq!(get(d, id).f, 18446744073709551616.0);
    let pos = find(d, r, "pos");
    assert_eq!(get(d, child(d, pos, 1)).kind, BK_DATA_K_INT);
    assert_eq!(get(d, child(d, pos, 0)).f, 1.5);
    assert_eq!(get(d, find(d, r, "ok")).b, 1);
    assert_eq!(kind(d, find(d, r, "n")), BK_DATA_K_NULL);
    assert_eq!(find(d, r, "missing"), 0);
    let mut p = 0;
    assert_eq!(unsafe { bk_data_node_parent(d, hp, &mut p) }, BK_OK);
    assert_eq!(p, r);
    assert_eq!(unsafe { bk_data_node_parent(d, r, &mut p) }, BK_OK);
    assert_eq!(p, 0);
    let mut at = BkDataPos::default();
    assert_eq!(unsafe { bk_data_node_pos(d, hp, &mut at) }, BK_OK);
    assert_eq!((at.line, at.column, at.offset), (1, 24, 23));
    // Writing matches Rust, compact and pretty.
    let rd = Document::parse_json(text).unwrap();
    assert_eq!(write(d, r, BK_DATA_JSON, None), rd.to_json(rd.root(), &WriteOptions::compact()).unwrap().as_bytes());
    let mut pretty = opts();
    pretty.indent = 2;
    assert_eq!(
        write(d, r, BK_DATA_JSON, Some(&pretty)),
        rd.to_json(rd.root(), &WriteOptions::pretty()).unwrap().as_bytes()
    );
    // A buffer too small: cut, full length reported.
    let mut buf = [0u8; 4];
    let mut n = 0;
    assert_eq!(unsafe { bk_data_write(d, r, BK_DATA_JSON, null(), buf.as_mut_ptr(), 4, &mut n) }, BK_OK);
    assert_eq!((&buf, n), (b"{\"na", rd.to_json(rd.root(), &WriteOptions::compact()).unwrap().len()));
    // No text for an int, no key in an array, no item past the end.
    let mut l = 0;
    assert_eq!(unsafe { bk_data_node_text(d, hp, null_mut(), 0, &mut l) }, BK_ERR_INVALID);
    assert_eq!(message(), "a node of kind int has no text");
    assert_eq!(unsafe { bk_data_node_key(d, pos, 0, null_mut(), 0, &mut l) }, BK_ERR_INVALID);
    let mut c = 0;
    assert_eq!(unsafe { bk_data_node_child(d, pos, 2, &mut c) }, BK_ERR_INVALID);
    assert_eq!(message(), "no item 2 (the node has 2)");
    assert_eq!(unsafe { bk_data_node_kind(d, 0, &mut c) }, BK_ERR_INVALID);
    assert_eq!(unsafe { bk_data_node_kind(d, 999, &mut c) }, BK_ERR_INVALID);
    assert_eq!(message(), "no node 999 in this document (removed, or never made)");
    free(d);
}

#[test]
fn errors_carry_position_path_and_text() {
    assert_eq!(try_parse(BK_DATA_JSON, b"{\"a\": 1,\n \"b\" 2}", None), Err(BK_ERR_DECODE));
    let msg = message();
    assert!(msg.starts_with("line 2, column 6: "), "{msg}");
    assert_eq!(error_position(), Some((2, 6, 14)));
    let t = grab_s(|b, c, l| unsafe { bk_data_error_text(b, c, l) });
    assert_eq!(format!("line 2, column 6: {t}"), msg);
    assert_eq!(grab_s(|b, c, l| unsafe { bk_data_error_path(b, c, l) }), "");
    // The binary form: line 0 and an offset.
    assert_eq!(try_parse(BK_DATA_BINARY, b"BKDT\x01\x00\x20", None), Err(BK_ERR_DECODE));
    assert_eq!(error_position(), Some((0, 0, 6)));
    assert_eq!(message(), "byte 6: unknown tag 0x20");
    // A success clears it, and so does a failure that is not about data.
    free(parse(BK_DATA_JSON, "1"));
    assert_eq!(error_position(), None);
    assert_eq!(try_parse(BK_DATA_JSON, b"[", None), Err(BK_ERR_DECODE));
    let mut r = 0;
    assert_eq!(unsafe { bk_data_root(null(), &mut r) }, BK_ERR_NULL);
    assert_eq!(error_position(), None);
    assert_eq!(grab_s(|b, c, l| unsafe { bk_data_error_text(b, c, l) }), "");
}

#[test]
fn handles_are_checked() {
    let d = new_doc();
    assert_eq!(kind(d, root(d)), BK_DATA_K_NULL);
    free(d);
    let mut r = 0;
    assert_eq!(unsafe { bk_data_root(d, &mut r) }, BK_ERR_HANDLE);
    assert_eq!(unsafe { bk_data_doc_free(d) }, BK_ERR_HANDLE);
    assert_eq!(unsafe { bk_data_doc_free(null_mut()) }, BK_OK);
    let d = new_doc();
    assert_eq!(unsafe { bk_data_root(d, null_mut()) }, BK_ERR_NULL);
    // A reader handle is not a document.
    let mut rd = null_mut();
    assert_eq!(unsafe { bk_data_reader_new(BK_DATA_JSON, null(), &mut rd) }, BK_OK);
    assert_eq!(unsafe { bk_data_root(rd as *const BkDataDoc, &mut r) }, BK_ERR_HANDLE);
    assert_eq!(unsafe { bk_data_reader_free(rd) }, BK_OK);
    free(d);
}

#[test]
fn building_matches_rust() {
    let d = new_doc();
    let r = root(d);
    assert_eq!(unsafe { bk_data_set(d, r, &val(BK_DATA_K_OBJECT)) }, BK_OK);
    add(d, r, Some("name"), &sval(BK_DATA_K_STRING, "Ship"));
    let hp = add(d, r, Some("hp"), &BkDataValue { i: 7, ..val(BK_DATA_K_INT) });
    let list = add(d, r, Some("list"), &val(BK_DATA_K_ARRAY));
    add(d, list, None, &BkDataValue { f: 2.5, ..val(BK_DATA_K_FLOAT) });
    add(d, list, None, &BkDataValue { b: 1, ..val(BK_DATA_K_BOOL) });
    add(d, list, None, &sval(BK_DATA_K_BIGNUM, "1e400"));
    let gone = add(d, list, None, &val(BK_DATA_K_NULL));
    add(d, r, Some("raw"), &sval(BK_DATA_K_BYTES, "\u{1}\u{2}"));
    // Inserting an existing key replaces its value in place, keeping its id.
    assert_eq!(add(d, r, Some("hp"), &BkDataValue { i: 9, ..val(BK_DATA_K_INT) }), hp);
    let (k, kl) = s("tag");
    let mut id = 0;
    assert_eq!(unsafe { bk_data_append(d, r, k, kl, &sval(BK_DATA_K_STRING, "a"), &mut id) }, BK_OK);
    assert_eq!(unsafe { bk_data_append(d, r, k, kl, &sval(BK_DATA_K_STRING, "b"), &mut id) }, BK_OK);
    assert_eq!(unsafe { bk_data_remove(d, gone) }, BK_OK);
    assert_eq!(unsafe { bk_data_node_kind(d, gone, &mut id) }, BK_ERR_INVALID);
    assert_eq!(unsafe { bk_data_remove(d, r) }, BK_ERR_INVALID);
    assert_eq!(message(), "the root cannot be removed");
    let mut all = [0u32; 4];
    let mut n = 0;
    assert_eq!(unsafe { bk_data_object_find_all(d, r, k, kl, all.as_mut_ptr(), 4, &mut n) }, BK_OK);
    assert_eq!(n, 2);
    assert_eq!(node_text(d, all[1]), b"b");

    let mut rd = Document::new();
    let rr = rd.root();
    rd.set(rr, Value::Object(vec![])).unwrap();
    rd.insert(rr, "name", "Ship").unwrap();
    rd.insert(rr, "hp", 9i64).unwrap();
    let l = rd.insert(rr, "list", Value::Array(vec![])).unwrap();
    rd.push(l, 2.5).unwrap();
    rd.push(l, true).unwrap();
    rd.push(l, Value::BigNum("1e400".into())).unwrap();
    rd.insert(rr, "raw", Value::Bytes(vec![1, 2])).unwrap();
    rd.append(rr, "tag", "a").unwrap();
    rd.append(rr, "tag", "b").unwrap();
    let bin = rd.to_binary(rr, &WriteOptions::default()).unwrap();
    assert_eq!(write(d, r, BK_DATA_BINARY, None), bin);
    let mut keep = opts();
    keep.duplicates = BK_DATA_DUP_KEEP;
    let back = try_parse(BK_DATA_BINARY, &bin, Some(&keep)).unwrap();
    assert_eq!(unsafe { bk_data_same(d, r, back, root(back)) }, 1);
    assert_eq!(unsafe { bk_data_same(d, r, d, list) }, 0);
    free(back);

    // Misuse: a key in an array, none in an object, a bad kind, an XML rule.
    let (mut o, mut ol) = (0, 0);
    assert_eq!(unsafe { bk_data_add(d, list, k, kl, &val(BK_DATA_K_NULL), &mut o) }, BK_ERR_INVALID);
    assert_eq!(unsafe { bk_data_add(d, r, null(), 0, &val(BK_DATA_K_NULL), &mut o) }, BK_ERR_INVALID);
    assert_eq!(message(), "an object entry needs a key");
    assert_eq!(unsafe { bk_data_add(d, hp, null(), 0, &val(BK_DATA_K_NULL), &mut o) }, BK_ERR_INVALID);
    assert_eq!(unsafe { bk_data_add(d, list, null(), 0, &val(42), &mut o) }, BK_ERR_INVALID);
    assert_eq!(unsafe { bk_data_add(d, list, null(), 0, &sval(BK_DATA_K_BIGNUM, "x"), &mut o) }, BK_ERR_INVALID);
    let bad_name = BkDataValue { name: "1x".as_ptr() as *const c_char, name_len: 2, ..val(BK_DATA_K_ELEMENT) };
    assert_eq!(unsafe { bk_data_add(d, list, null(), 0, &bad_name, &mut o) }, BK_ERR_INVALID);
    // Copies, from another document and from this one.
    let src = parse(BK_DATA_JSON, r#"{"deep": [1, {"x": "y"}]}"#);
    let (ck, ckl) = s("copy");
    assert_eq!(unsafe { bk_data_add_copy(d, r, ck, ckl, src, root(src), &mut o) }, BK_OK);
    assert_eq!(unsafe { bk_data_same(d, o, src, root(src)) }, 1);
    assert_eq!(unsafe { bk_data_add_copy(d, list, null(), 0, d, o, &mut ol) }, BK_OK);
    assert_eq!(unsafe { bk_data_same(d, ol, src, root(src)) }, 1);
    assert_eq!(unsafe { bk_data_add_copy(src, 0, null(), 0, d, list, &mut ol) }, BK_OK);
    assert_eq!(ol, root(src));
    assert_eq!(kind(src, ol), BK_DATA_K_ARRAY);
    free(src);
    free(d);
}

#[test]
fn xml_elements() {
    let text = r#"<r xmlns:p="urn:x"><p:a p:k="v" b="2">hi<!--c--><b/><![CDATA[ there]]></p:a><?go now?></r>"#;
    let d = parse(BK_DATA_XML, text);
    let r = root(d);
    assert_eq!(kind(d, r), BK_DATA_K_ARRAY);
    let e = child(d, r, 0);
    assert_eq!(kind(d, e), BK_DATA_K_ELEMENT);
    assert_eq!(grab_s(|b, c, l| unsafe { bk_data_node_name(d, e, b, c, l) }), "r");
    let a = child(d, e, 0);
    let mut n = 0;
    assert_eq!(unsafe { bk_data_element_attr_count(d, a, &mut n) }, BK_OK);
    assert_eq!(n, 2);
    assert_eq!(grab_s(|b, c, l| unsafe { bk_data_element_attr_name(d, a, 1, b, c, l) }), "b");
    assert_eq!(grab_s(|b, c, l| unsafe { bk_data_element_attr_value(d, a, 0, b, c, l) }), "v");
    let (bn, bl) = s("b");
    let mut buf = [0u8; 8];
    assert_eq!(unsafe { bk_data_element_attr(d, a, bn, bl, buf.as_mut_ptr(), 8, &mut n) }, 1);
    assert_eq!(&buf[..n], b"2");
    let (zn, zl) = s("z");
    assert_eq!(unsafe { bk_data_element_attr(d, a, zn, zl, buf.as_mut_ptr(), 8, &mut n) }, 0);
    let mut p = BkDataPos::default();
    assert_eq!(unsafe { bk_data_element_attr_pos(d, a, bn, bl, &mut p) }, 1);
    assert_eq!((p.line, p.column), (1, 33));
    assert_eq!(grab_s(|b, c, l| unsafe { bk_data_element_text(d, a, b, c, l) }), "hi there");
    assert_eq!(grab_s(|b, c, l| unsafe { bk_data_element_namespace(d, a, b, c, l) }), "urn:x");
    assert_eq!(unsafe { bk_data_element_namespace(d, e, null_mut(), 0, &mut n) }, 0);
    let (kn, kl) = s("p:k");
    assert_eq!(unsafe { bk_data_element_attr_namespace(d, a, kn, kl, buf.as_mut_ptr(), 8, &mut n) }, 1);
    assert_eq!(&buf[..n], b"urn:x");
    let pi = child(d, e, 1);
    assert_eq!(kind(d, pi), BK_DATA_K_INSTRUCTION);
    assert_eq!(grab_s(|b, c, l| unsafe { bk_data_node_name(d, pi, b, c, l) }), "go");
    assert_eq!(node_text(d, pi), b"now");
    assert_eq!(get(d, pi).name_len, 2);
    // Changing attributes and text.
    let (vn, vl) = s("3");
    assert_eq!(unsafe { bk_data_element_set_attr(d, a, bn, bl, vn, vl) }, BK_OK);
    assert_eq!(unsafe { bk_data_element_remove_attr(d, a, kn, kl) }, 1);
    assert_eq!(unsafe { bk_data_element_remove_attr(d, a, kn, kl) }, 0);
    assert_eq!(unsafe { bk_data_element_set_attr(d, a, vn, vl, vn, vl) }, BK_ERR_INVALID);
    assert_eq!(unsafe { bk_data_normalize_text(d, a) }, BK_OK);
    let mut want = Document::parse_xml(text).unwrap();
    let wa = want.node(want.xml_element().unwrap()).unwrap().at(0).unwrap().id();
    want.set_attr(wa, "b", "3").unwrap();
    want.remove_attr(wa, "p:k").unwrap();
    want.normalize_text(wa).unwrap();
    let w = want.to_xml(want.root(), &WriteOptions::compact()).unwrap();
    assert_eq!(write(d, r, BK_DATA_XML, None), w.as_bytes());
    assert_eq!(unsafe { bk_data_element_attr_count(d, pi, &mut n) }, BK_ERR_INVALID);
    assert_eq!(message(), "that node is not an element");
    // Building an element with children.
    let b = new_doc();
    let br = root(b);
    let elem = BkDataValue { name: "item".as_ptr() as *const c_char, name_len: 4, ..val(BK_DATA_K_ELEMENT) };
    assert_eq!(unsafe { bk_data_set(b, br, &elem) }, BK_OK);
    add(b, br, None, &sval(BK_DATA_K_STRING, "x < y"));
    add(b, br, None, &sval(BK_DATA_K_COMMENT, "note"));
    let ins = BkDataValue { name: "pi".as_ptr() as *const c_char, name_len: 2, ..sval(BK_DATA_K_INSTRUCTION, "d") };
    add(b, br, None, &ins);
    assert_eq!(write(b, br, BK_DATA_XML, None), b"<item>x &lt; y<!--note--><?pi d?></item>");
    free(b);
    free(d);
}

#[test]
fn files_load_and_save() {
    let dir = std::env::temp_dir().join(format!("bk_ffi_data_{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("a.csv");
    let ps = path.to_str().unwrap();
    let d = parse(BK_DATA_JSON, r#"[["a","b"],[1,"x,y"]]"#);
    let (p, pl) = s(ps);
    assert_eq!(unsafe { bk_data_save(d, root(d), BK_DATA_CSV, p, pl, null()) }, BK_OK);
    assert_eq!(std::fs::read_to_string(&path).unwrap(), "a,b\n1,\"x,y\"\n");
    let mut o = opts();
    o.csv.header = 1;
    o.csv.infer = 1;
    let mut l = null_mut();
    assert_eq!(unsafe { bk_data_load(BK_DATA_CSV, p, pl, &o, &mut l) }, BK_OK);
    assert_eq!(get(l, find(l, child(l, root(l), 0), "a")).i, 1);
    free(l);
    let missing = dir.join("none.json");
    let (m, ml) = s(missing.to_str().unwrap());
    assert_eq!(unsafe { bk_data_load(BK_DATA_JSON, m, ml, null(), &mut l) }, BK_ERR_IO);
    assert!(message().starts_with("could not read "));
    let nowhere = dir.join("no/such/dir.json");
    let (w, wl) = s(nowhere.to_str().unwrap());
    assert_eq!(unsafe { bk_data_save(d, root(d), BK_DATA_JSON, w, wl, null()) }, BK_ERR_IO);
    free(d);
    std::fs::remove_dir_all(&dir).unwrap();
}

// ------------------------------------------------------------------ streaming

fn reader(format: u32, o: Option<&BkDataOptions>) -> *mut BkDataReader {
    let mut r = null_mut();
    let op = o.map_or(null(), |o| o as *const _);
    assert_eq!(unsafe { bk_data_reader_new(format, op, &mut r) }, BK_OK, "{}", message());
    r
}

fn blank_event() -> BkDataEvent {
    BkDataEvent {
        kind: 0,
        b: 0,
        i: 0,
        f: 0.0,
        text: null(),
        text_len: 0,
        name: null(),
        name_len: 0,
        attrs: null(),
        attr_count: 0,
        pos: BkDataPos::default(),
    }
}

/// An event read from a reader, with its strings.
#[derive(Clone, Debug, PartialEq)]
struct Ev {
    kind: u32,
    b: u8,
    i: i64,
    f: u64,
    text: Vec<u8>,
    name: String,
    attrs: Vec<(String, String)>,
    pos: (u32, u32, u64),
}

/// Reads everything from `input` fed in pieces of `piece` bytes: the events, or the error code and message.
fn read_events(format: u32, input: &[u8], piece: usize, o: Option<&BkDataOptions>) -> Result<Vec<Ev>, (i32, String)> {
    let r = reader(format, o);
    let mut evs = Vec::new();
    let mut chunks = input.chunks(piece.max(1));
    let res = loop {
        let mut e = blank_event();
        match unsafe { bk_data_reader_next(r, &mut e) } {
            BK_DATA_EVENT => {
                let attrs = (0..e.attr_count)
                    .map(|i| {
                        let n = grab_s(|b, c, l| unsafe { bk_data_reader_attr_name(r, i, b, c, l) });
                        (n, grab_s(|b, c, l| unsafe { bk_data_reader_attr_value(r, i, b, c, l) }))
                    })
                    .collect();
                evs.push(Ev {
                    kind: e.kind,
                    b: e.b,
                    i: e.i,
                    f: e.f.to_bits(),
                    text: grab(|b, c, l| unsafe { bk_data_reader_text(r, b, c, l) }),
                    name: grab_s(|b, c, l| unsafe { bk_data_reader_name(r, b, c, l) }),
                    attrs,
                    pos: (e.pos.line, e.pos.column, e.pos.offset),
                });
                assert_eq!(evs.last().unwrap().text.len(), e.text_len);
            }
            BK_DATA_NEED_MORE => match chunks.next() {
                Some(c) => {
                    let code = unsafe { bk_data_reader_feed(r, c.as_ptr(), c.len()) };
                    if code != BK_OK {
                        break Err((code, message()));
                    }
                }
                None => assert_eq!(unsafe { bk_data_reader_finish(r) }, BK_OK),
            },
            BK_DATA_END => break Ok(evs),
            code => break Err((code, message())),
        }
    };
    assert_eq!(unsafe { bk_data_reader_free(r) }, BK_OK);
    res
}

fn to_event(e: &Ev, attrs: &[BkDataAttr]) -> BkDataEvent {
    BkDataEvent {
        kind: e.kind,
        b: e.b,
        i: e.i,
        f: f64::from_bits(e.f),
        text: e.text.as_ptr() as *const c_char,
        text_len: e.text.len(),
        name: e.name.as_ptr() as *const c_char,
        name_len: e.name.len(),
        attrs: attrs.as_ptr(),
        attr_count: attrs.len(),
        pos: BkDataPos { line: e.pos.0, column: e.pos.1, offset: e.pos.2 },
    }
}

fn writer(format: u32, o: Option<&BkDataOptions>) -> *mut BkDataWriter {
    let mut w = null_mut();
    let op = o.map_or(null(), |o| o as *const _);
    assert_eq!(unsafe { bk_data_writer_new(format, op, &mut w) }, BK_OK, "{}", message());
    w
}

fn put(w: *mut BkDataWriter, e: &Ev) -> i32 {
    let attrs: Vec<BkDataAttr> = e
        .attrs
        .iter()
        .map(|(n, v)| BkDataAttr {
            name: n.as_ptr() as *const c_char,
            name_len: n.len(),
            value: v.as_ptr() as *const c_char,
            value_len: v.len(),
        })
        .collect();
    unsafe { bk_data_writer_write(w, &to_event(e, &attrs)) }
}

/// Everything a memory writer holds, taken in pieces of `piece` bytes.
fn take_all(w: *mut BkDataWriter, piece: usize) -> Vec<u8> {
    let mut all = Vec::new();
    let mut buf = vec![0u8; piece];
    loop {
        let mut n = 0;
        assert_eq!(unsafe { bk_data_writer_take(w, buf.as_mut_ptr(), piece, &mut n) }, BK_OK);
        if n == 0 {
            return all;
        }
        all.extend_from_slice(&buf[..n]);
    }
}

/// Events written to a fresh writer: the bytes.
fn write_events(format: u32, evs: &[Ev], o: Option<&BkDataOptions>) -> Vec<u8> {
    let w = writer(format, o);
    let wrap = format == BK_DATA_XML;
    let (open, close) = (ev(BK_DATA_EV_START_ARRAY, ""), ev(BK_DATA_EV_END_ARRAY, ""));
    let all: Vec<&Ev> = wrap.then_some(&open).into_iter().chain(evs).chain(wrap.then_some(&close)).collect();
    for e in all {
        assert_eq!(put(w, e), BK_OK, "{}", message());
    }
    assert_eq!(unsafe { bk_data_writer_finish(w) }, BK_OK, "{}", message());
    let out = take_all(w, 7);
    assert_eq!(unsafe { bk_data_writer_free(w) }, BK_OK);
    out
}

const SAMPLES: &[(u32, &str)] = &[
    (BK_DATA_JSON, r#"{"a": [1, -2.5, "x\u00e9", null, true, 1e999], "b": {}, "c": [[]]}"#),
    (BK_DATA_XML, r#"<?xml version="1.0"?><!DOCTYPE r><r a="1" b="&amp;"><!--c--><x>t</x><![CDATA[d]]><?p q?></r>"#),
    (BK_DATA_CSV, "a,b\n\"x,1\",2\n\n3,\"\"\"q\"\"\"\n"),
];

#[test]
fn reader_events_and_writer_round_trip() {
    for &(format, text) in SAMPLES {
        let whole = read_events(format, text.as_bytes(), usize::MAX, None).unwrap();
        for piece in 1..6 {
            assert_eq!(read_events(format, text.as_bytes(), piece, None).unwrap(), whole, "format {format}");
        }
        if format == BK_DATA_CSV {
            let kinds: Vec<u32> = whole.iter().map(|e| e.kind).collect();
            assert_eq!(kinds.iter().filter(|&&k| k == BK_DATA_EV_END_ROW).count(), 3);
            assert_eq!(whole[3].text, b"x,1");
            assert_eq!(whole[3].b, 1);
            let w = writer(BK_DATA_CSV, None);
            assert_eq!(put(w, &whole[0]), BK_ERR_INVALID);
            assert!(message().starts_with("FIELD and END_ROW are only read"));
            assert_eq!(unsafe { bk_data_writer_free(w) }, BK_OK);
            continue;
        }
        let d = parse(format, text);
        let mut o = opts();
        o.non_finite = BK_DATA_NONFINITE_NULL;
        assert_eq!(write_events(format, &whole, Some(&o)), write(d, root(d), format, Some(&o)), "format {format}");
        free(d);
    }
    // Binary: events from a binary reader, written back, give the same bytes.
    let d = parse(BK_DATA_JSON, SAMPLES[0].1);
    let bin = write(d, root(d), BK_DATA_BINARY, None);
    let evs = read_events(BK_DATA_BINARY, &bin, 3, None).unwrap();
    assert_eq!(write_events(BK_DATA_BINARY, &evs, None), bin);
    free(d);
    // An error sticks.
    let (code, msg) = read_events(BK_DATA_JSON, b"[1,]", 1, None).unwrap_err();
    assert_eq!((code, msg.as_str()), (BK_ERR_DECODE, "line 1, column 4: a trailing comma is not allowed"));
}

fn next_docs(format: u32, input: &[u8], o: Option<&BkDataOptions>) -> Vec<String> {
    let r = reader(format, o);
    assert_eq!(unsafe { bk_data_reader_feed(r, input.as_ptr(), input.len()) }, BK_OK);
    assert_eq!(unsafe { bk_data_reader_finish(r) }, BK_OK);
    let mut out = Vec::new();
    loop {
        let mut d = null_mut();
        match unsafe { bk_data_reader_next_document(r, &mut d) } {
            BK_DATA_EVENT => {
                out.push(String::from_utf8(write(d, root(d), BK_DATA_JSON, None)).unwrap());
                free(d);
            }
            BK_DATA_END => break,
            code => panic!("{code}: {}", message()),
        }
    }
    let mut e = blank_event();
    assert_eq!(unsafe { bk_data_reader_next(r, &mut e) }, BK_ERR_INVALID);
    assert!(message().starts_with("this reader gives documents"));
    assert_eq!(unsafe { bk_data_reader_free(r) }, BK_OK);
    out
}

#[test]
fn documents_one_per_value_or_row() {
    let mut o = opts();
    o.multiple = 1;
    assert_eq!(next_docs(BK_DATA_JSON, b"{\"a\":1}\n[2]\n\"x\"\n", Some(&o)), ["{\"a\":1}", "[2]", "\"x\""]);
    assert_eq!(next_docs(BK_DATA_JSON, b" 7 ", None), ["7"]);
    let mut c = opts();
    c.csv.header = 1;
    c.csv.infer = 1;
    assert_eq!(
        next_docs(BK_DATA_CSV, b"name,hp\nann,30\nbob,\n", Some(&c)),
        ["{\"name\":\"ann\",\"hp\":30}", "{\"name\":\"bob\",\"hp\":null}"]
    );
    assert_eq!(next_docs(BK_DATA_CSV, b"a,b\n1,2\n", None), ["[\"a\",\"b\"]", "[\"1\",\"2\"]"]);
    // XML: each top-level node, whitespace between them skipped.
    let r = reader(BK_DATA_XML, None);
    let t = b"<!--c-->\n<r a=\"1\"><x/></r>\n";
    assert_eq!(unsafe { bk_data_reader_feed(r, t.as_ptr(), t.len()) }, BK_OK);
    assert_eq!(unsafe { bk_data_reader_finish(r) }, BK_OK);
    let mut kinds = Vec::new();
    loop {
        let mut d = null_mut();
        match unsafe { bk_data_reader_next_document(r, &mut d) } {
            BK_DATA_EVENT => {
                kinds.push(kind(d, root(d)));
                free(d);
            }
            BK_DATA_END => break,
            code => panic!("{code}: {}", message()),
        }
    }
    assert_eq!(kinds, [BK_DATA_K_COMMENT, BK_DATA_K_ELEMENT]);
    assert_eq!(unsafe { bk_data_reader_free(r) }, BK_OK);
    // A row of the wrong width, and events first then documents.
    let r = reader(BK_DATA_CSV, None);
    let t = b"a,b\n1\n";
    assert_eq!(unsafe { bk_data_reader_feed(r, t.as_ptr(), t.len()) }, BK_OK);
    let mut d = null_mut();
    assert_eq!(unsafe { bk_data_reader_next_document(r, &mut d) }, BK_DATA_EVENT);
    free(d);
    assert_eq!(unsafe { bk_data_reader_next_document(r, &mut d) }, BK_ERR_DECODE);
    assert_eq!(message(), "line 2, column 1: this row has 1 field, but the first row has 2");
    assert_eq!(unsafe { bk_data_reader_free(r) }, BK_OK);
    let r = reader(BK_DATA_JSON, None);
    let mut e = blank_event();
    assert_eq!(unsafe { bk_data_reader_next(r, &mut e) }, BK_DATA_NEED_MORE);
    assert_eq!(unsafe { bk_data_reader_next_document(r, &mut d) }, BK_ERR_INVALID);
    assert!(message().starts_with("this reader gives events"));
    assert_eq!(unsafe { bk_data_reader_free(r) }, BK_OK);
}

fn ev(kind: u32, text: &str) -> Ev {
    Ev { kind, b: 0, i: 0, f: 0, text: text.as_bytes().to_vec(), name: String::new(), attrs: vec![], pos: (0, 0, 0) }
}

#[test]
fn writers_check_order_and_stream() {
    let evs = [
        ev(BK_DATA_EV_START_OBJECT, ""),
        ev(BK_DATA_EV_KEY, "a"),
        Ev { i: 1, ..ev(BK_DATA_EV_INT, "") },
        ev(BK_DATA_EV_KEY, "b"),
        ev(BK_DATA_EV_START_ARRAY, ""),
        ev(BK_DATA_EV_STRING, "x"),
        ev(BK_DATA_EV_END_ARRAY, ""),
        ev(BK_DATA_EV_END_OBJECT, ""),
    ];
    assert_eq!(write_events(BK_DATA_JSON, &evs, None), br#"{"a":1,"b":["x"]}"#);
    // Order errors stick; finishing with open containers fails.
    let w = writer(BK_DATA_JSON, None);
    assert_eq!(put(w, &ev(BK_DATA_EV_KEY, "a")), BK_ERR_INVALID);
    assert_eq!(message(), "a key can only be written inside an object");
    assert_eq!(put(w, &ev(BK_DATA_EV_NULL, "")), BK_ERR_INVALID);
    assert_eq!(unsafe { bk_data_writer_free(w) }, BK_OK);
    let w = writer(BK_DATA_JSON, None);
    assert_eq!(put(w, &evs[0]), BK_OK);
    let mut depth = 0;
    assert_eq!(unsafe { bk_data_writer_depth(w, &mut depth) }, BK_OK);
    assert_eq!(depth, 1);
    assert_eq!(unsafe { bk_data_writer_finish(w) }, BK_ERR_INVALID);
    assert_eq!(message(), "1 container is still open");
    assert_eq!(put(w, &evs[0]), BK_ERR_INVALID);
    assert_eq!(message(), "this writer is finished");
    assert_eq!(unsafe { bk_data_writer_free(w) }, BK_OK);
    // A big array arrives before finish, in pieces.
    let d = new_doc();
    let r = root(d);
    assert_eq!(unsafe { bk_data_set(d, r, &val(BK_DATA_K_ARRAY)) }, BK_OK);
    for i in 0..30000 {
        add(d, r, None, &BkDataValue { i, ..val(BK_DATA_K_INT) });
    }
    let w = writer(BK_DATA_JSON, None);
    assert_eq!(unsafe { bk_data_writer_write_node(w, d, r) }, BK_OK);
    let mut pending = 0;
    assert_eq!(unsafe { bk_data_writer_pending(w, &mut pending) }, BK_OK);
    assert!(pending > 0);
    let mut got = take_all(w, 1000);
    assert_eq!(unsafe { bk_data_writer_finish(w) }, BK_OK);
    got.extend(take_all(w, 1000));
    assert_eq!(got, write(d, r, BK_DATA_JSON, None));
    assert_eq!(unsafe { bk_data_writer_free(w) }, BK_OK);
    // CSV columns up front give a header with no rows; columns only on CSV.
    let w = writer(BK_DATA_CSV, None);
    let names =
        ["a", "b"].map(|n| BkDataAttr { name: n.as_ptr() as *const c_char, name_len: 1, value: null(), value_len: 0 });
    assert_eq!(unsafe { bk_data_writer_columns(w, names.as_ptr(), 2) }, BK_OK);
    assert_eq!(put(w, &ev(BK_DATA_EV_START_ARRAY, "")), BK_OK);
    assert_eq!(put(w, &ev(BK_DATA_EV_END_ARRAY, "")), BK_OK);
    assert_eq!(unsafe { bk_data_writer_finish(w) }, BK_OK, "{}", message());
    assert_eq!(take_all(w, 4), b"a,b\n");
    assert_eq!(unsafe { bk_data_writer_free(w) }, BK_OK);
    let w = writer(BK_DATA_JSON, None);
    assert_eq!(unsafe { bk_data_writer_columns(w, names.as_ptr(), 2) }, BK_ERR_INVALID);
    assert_eq!(unsafe { bk_data_writer_free(w) }, BK_OK);
    // JSON Lines and several binary values; a file writer.
    let one = parse(BK_DATA_JSON, r#"{"k": [1]}"#);
    let mut w = null_mut();
    assert_eq!(unsafe { bk_data_writer_new_lines(null(), 0, null(), &mut w) }, BK_OK);
    for _ in 0..2 {
        assert_eq!(unsafe { bk_data_writer_write_node(w, one, root(one)) }, BK_OK);
    }
    assert_eq!(unsafe { bk_data_writer_finish(w) }, BK_OK);
    assert_eq!(take_all(w, 5), b"{\"k\":[1]}\n{\"k\":[1]}\n");
    assert_eq!(unsafe { bk_data_writer_free(w) }, BK_OK);
    let mut pretty = opts();
    pretty.indent = 2;
    assert_eq!(unsafe { bk_data_writer_new_lines(null(), 0, &pretty, &mut w) }, BK_ERR_INVALID);
    assert_eq!(unsafe { bk_data_writer_new_multiple(null(), 0, null(), &mut w) }, BK_OK);
    for _ in 0..3 {
        assert_eq!(unsafe { bk_data_writer_write_node(w, one, root(one)) }, BK_OK);
    }
    assert_eq!(unsafe { bk_data_writer_finish(w) }, BK_OK);
    let bin = take_all(w, 64);
    assert_eq!(unsafe { bk_data_writer_free(w) }, BK_OK);
    let mut m = opts();
    m.multiple = 1;
    let back = try_parse(BK_DATA_BINARY, &bin, Some(&m)).unwrap();
    assert_eq!(len(back, root(back)), 3);
    free(back);
    let path = std::env::temp_dir().join(format!("bk_ffi_data_w_{}.xml", std::process::id()));
    let (p, pl) = s(path.to_str().unwrap());
    let x = parse(BK_DATA_XML, "<a b=\"c\">d</a>");
    assert_eq!(unsafe { bk_data_writer_new_file(BK_DATA_XML, p, pl, null(), &mut w) }, BK_OK);
    assert_eq!(unsafe { bk_data_writer_write_node(w, x, root(x)) }, BK_OK);
    let mut n = 0;
    assert_eq!(unsafe { bk_data_writer_take(w, null_mut(), 0, &mut n) }, BK_ERR_INVALID);
    assert_eq!(message(), "this writer writes to a file");
    assert_eq!(unsafe { bk_data_writer_finish(w) }, BK_OK);
    assert_eq!(unsafe { bk_data_writer_free(w) }, BK_OK);
    assert_eq!(std::fs::read_to_string(&path).unwrap(), "<a b=\"c\">d</a>");
    std::fs::remove_file(&path).unwrap();
    free(x);
    free(one);
    free(d);
}

// ------------------------------------------------------------------ ECS

fn ecs_world() -> (*mut BkEcsWorld, u32) {
    let mut w = null_mut();
    assert_eq!(unsafe { bk_ecs_world_new(&mut w) }, BK_OK);
    let field = |n: &'static str, kind| BkEcsFieldDef {
        name: n.as_ptr() as *const c_char,
        name_len: n.len(),
        kind,
        options: null(),
        options_len: 0,
    };
    let defs = [field("hp", BK_ECS_FIELD_I32), field("target", BK_ECS_FIELD_ENTITY)];
    let (n, nl) = s("Stats");
    let mut id = 0;
    assert_eq!(unsafe { bk_ecs_register(w, n, nl, defs.as_ptr(), 2, &mut id) }, BK_OK, "{}", message());
    (w, id)
}

fn spawn(w: *mut BkEcsWorld) -> u64 {
    let mut e = 0;
    assert_eq!(unsafe { bk_ecs_spawn(w, &mut e) }, BK_OK);
    e
}

fn ecs_value(kind: u32) -> BkEcsValue {
    BkEcsValue {
        kind,
        i: 0,
        u: 0,
        f: 0.0,
        v: BkVec2 { x: 0.0, y: 0.0 },
        color: 0,
        entity: 0,
        text: null(),
        text_len: 0,
    }
}

#[test]
fn entity_maps() {
    let (w, _) = ecs_world();
    let (a, b) = (spawn(w), spawn(w));
    let mut m = null_mut();
    assert_eq!(unsafe { bk_ecs_entity_map_new(&mut m) }, BK_OK);
    let mut n = 0;
    assert_eq!(unsafe { bk_ecs_entity_map_insert(m, a, &mut n) }, BK_OK);
    assert_eq!(n, 1);
    assert_eq!(unsafe { bk_ecs_entity_map_insert(m, a, &mut n) }, BK_OK);
    assert_eq!(n, 1);
    assert_eq!(unsafe { bk_ecs_entity_map_bind(m, 5, b) }, 1);
    assert_eq!(unsafe { bk_ecs_entity_map_bind(m, 6, b) }, 0);
    assert_eq!(unsafe { bk_ecs_entity_map_bind(m, 0, a) }, 0);
    assert_eq!(unsafe { bk_ecs_entity_map_local(m, b, &mut n) }, 1);
    assert_eq!(n, 5);
    let mut e = 0;
    assert_eq!(unsafe { bk_ecs_entity_map_entity(m, 1, &mut e) }, 1);
    assert_eq!(e, a);
    assert_eq!(unsafe { bk_ecs_entity_map_entity(m, 2, &mut e) }, 0);
    let mut l = 0;
    assert_eq!(unsafe { bk_ecs_entity_map_len(m, &mut l) }, BK_OK);
    assert_eq!(l, 2);
    let (mut nums, mut ents) = ([0u32; 1], [0u64; 1]);
    assert_eq!(unsafe { bk_ecs_entity_map_entries(m, nums.as_mut_ptr(), ents.as_mut_ptr(), 1, &mut l) }, BK_OK);
    assert_eq!((nums, ents, l), ([1], [a], 2));
    assert_eq!(unsafe { bk_ecs_entity_map_free(m) }, BK_OK);
    assert_eq!(unsafe { bk_ecs_entity_map_len(m, &mut l) }, BK_ERR_HANDLE);
    assert_eq!(unsafe { bk_ecs_world_free(w) }, BK_OK);
}

#[test]
fn components_to_and_from_data() {
    let (w, stats) = ecs_world();
    let (a, b, c) = (spawn(w), spawn(w), spawn(w));
    assert_eq!(unsafe { bk_ecs_add_id(w, a, stats) }, 1);
    assert_eq!(unsafe { bk_ecs_set_field(w, a, stats, 0, &BkEcsValue { i: 7, ..ecs_value(BK_ECS_FIELD_I32) }) }, BK_OK);
    let t = BkEcsValue { entity: b, ..ecs_value(BK_ECS_FIELD_ENTITY) };
    assert_eq!(unsafe { bk_ecs_set_field(w, a, stats, 1, &t) }, BK_OK);
    let mut m = null_mut();
    assert_eq!(unsafe { bk_ecs_entity_map_new(&mut m) }, BK_OK);
    let mut n = 0;
    unsafe {
        bk_ecs_entity_map_insert(m, a, &mut n);
        bk_ecs_entity_map_insert(m, b, &mut n);
    }
    let d = new_doc();
    let mut id = 0;
    assert_eq!(unsafe { bk_ecs_component_to_data(w, a, stats, m, d, 0, null(), 0, &mut id) }, BK_OK, "{}", message());
    assert_eq!(id, root(d));
    assert_eq!(write(d, id, BK_DATA_JSON, None), br#"{"hp":7,"target":2}"#);
    // Without a map, entities are null; under a parent with a key.
    assert_eq!(unsafe { bk_data_set(d, root(d), &val(BK_DATA_K_OBJECT)) }, BK_OK);
    let (k, kl) = s("stats");
    assert_eq!(unsafe { bk_ecs_component_to_data(w, a, stats, null(), d, root(d), k, kl, &mut id) }, BK_OK);
    assert_eq!(write(d, root(d), BK_DATA_JSON, None), br#"{"stats":{"hp":7,"target":null}}"#);
    let mut t = BkEcsTransform { pos: BkVec2 { x: 0.0, y: 0.0 }, angle: 0.0, scale: BkVec2 { x: 1.0, y: 1.0 } };
    t.pos.x = 1.5;
    assert_eq!(unsafe { bk_ecs_set_transform(w, a, &t) }, BK_OK);
    assert_eq!(unsafe { bk_ecs_component_to_data(w, a, BK_ECS_C_TRANSFORM2D, m, d, 0, null(), 0, &mut id) }, BK_OK);
    assert_eq!(get(d, child(d, find(d, id, "pos"), 0)).f, 1.5);
    // Missing component, dead entity.
    assert_eq!(unsafe { bk_ecs_component_to_data(w, c, stats, m, d, 0, null(), 0, &mut id) }, BK_ERR_INVALID);
    free(d);

    // From data: numbers through the map, missing fields kept, errors with a path and position.
    let src = parse(BK_DATA_JSON, r#"{"hp": 9, "target": 2}"#);
    assert_eq!(unsafe { bk_ecs_component_from_data(w, c, stats, src, root(src), m, null()) }, BK_OK, "{}", message());
    let mut v = ecs_value(0);
    assert_eq!(unsafe { bk_ecs_get_field(w, c, stats, 0, &mut v) }, BK_OK);
    assert_eq!(v.i, 9);
    assert_eq!(unsafe { bk_ecs_get_field(w, c, stats, 1, &mut v) }, BK_OK);
    assert_eq!(v.entity, b);
    free(src);
    let bad = parse(BK_DATA_JSON, "{\"hp\": 1,\n \"target\": 7}");
    assert_eq!(unsafe { bk_ecs_component_from_data(w, c, stats, bad, root(bad), m, null()) }, BK_ERR_DECODE);
    assert_eq!(message(), "line 2, column 12: target: no entity 7 in this document");
    assert_eq!(grab_s(|b, c, l| unsafe { bk_data_error_path(b, c, l) }), "target");
    assert_eq!(error_position(), Some((2, 12, 21)));
    assert_eq!(unsafe { bk_ecs_get_field(w, c, stats, 0, &mut v) }, BK_OK);
    assert_eq!(v.i, 9, "nothing changes on an error");
    free(bad);
    let extra = parse(BK_DATA_XML, r#"<stats hp="3" size="2"/>"#);
    let e = child(extra, root(extra), 0);
    let strict = BkDataMapOptions { unknown_fields: BK_DATA_UNKNOWN_ERROR, from_text: 0 };
    assert_eq!(unsafe { bk_ecs_component_from_data(w, c, stats, extra, e, null(), &strict) }, BK_ERR_DECODE);
    assert_eq!(message(), "line 1, column 15: unknown field \"size\"");
    assert_eq!(unsafe { bk_ecs_component_from_data(w, c, stats, extra, e, null(), null()) }, BK_OK);
    assert_eq!(unsafe { bk_ecs_get_field(w, c, stats, 0, &mut v) }, BK_OK);
    assert_eq!(v.i, 3);
    let wrong = BkDataMapOptions { unknown_fields: 9, from_text: 0 };
    assert_eq!(unsafe { bk_ecs_component_from_data(w, c, stats, extra, e, null(), &wrong) }, BK_ERR_INVALID);
    free(extra);
    assert_eq!(unsafe { bk_ecs_entity_map_free(m) }, BK_OK);
    assert_eq!(unsafe { bk_ecs_world_free(w) }, BK_OK);
}

// ------------------------------------------------------------------ properties

fn json_value() -> impl Strategy<Value = Value> {
    let leaf = prop_oneof![
        Just(Value::Null),
        any::<bool>().prop_map(Value::Bool),
        any::<i64>().prop_map(Value::Int),
        (-1e300f64..1e300).prop_map(Value::Float),
        "[a-z\u{e9}\u{1F600}\"\\\\\n]{0,6}".prop_map(Value::String),
    ];
    leaf.prop_recursive(3, 24, 4, |inner| {
        prop_oneof![
            prop::collection::vec(inner.clone(), 0..4).prop_map(Value::Array),
            prop::collection::vec(("[a-c]{1,2}", inner), 0..4).prop_map(|kv| {
                let mut seen = std::collections::BTreeSet::new();
                Value::Object(kv.into_iter().filter(|(k, _)| seen.insert(k.clone())).collect())
            }),
        ]
    })
}

fn check_round_trip(v: &Value, piece: usize) {
    let rd = Document::from_value(v).unwrap();
    let text = rd.to_json(rd.root(), &WriteOptions::compact()).unwrap();
    let d = parse(BK_DATA_JSON, &text);
    assert_eq!(write(d, root(d), BK_DATA_JSON, None), text.as_bytes());
    let evs = read_events(BK_DATA_JSON, text.as_bytes(), piece, None).unwrap();
    assert_eq!(evs, read_events(BK_DATA_JSON, text.as_bytes(), usize::MAX, None).unwrap());
    assert_eq!(write_events(BK_DATA_JSON, &evs, None), text.as_bytes());
    for format in [BK_DATA_XML, BK_DATA_BINARY] {
        let opts = ReadOptions::default();
        let elem = brightkiln::data::to_element("v", v);
        let (src, bytes) = match (format, elem) {
            (BK_DATA_XML, Ok(e)) => {
                let x = Document::from_value(&e).unwrap();
                (x.clone(), x.to_xml(x.root(), &WriteOptions::compact()).unwrap().into_bytes())
            }
            (BK_DATA_XML, Err(_)) => continue,
            _ => (rd.clone(), rd.to_binary(rd.root(), &WriteOptions::default()).unwrap()),
        };
        let evs = read_events(format, &bytes, piece, None).unwrap();
        assert_eq!(write_events(format, &evs, None), bytes);
        let back = Document::read_binary(&write(d, root(d), BK_DATA_BINARY, None), &opts).unwrap();
        assert!(back.same(back.root(), &rd, rd.root()));
        drop(src);
    }
    free(d);
}

fn check_hostile(format: u32, bytes: &[u8], piece: usize) {
    match try_parse(format, bytes, None) {
        Ok(d) => free(d),
        Err(code) => assert_eq!(code, BK_ERR_DECODE, "{}", message()),
    }
    if let Err((code, _)) = read_events(format, bytes, piece, None) {
        assert_eq!(code, BK_ERR_DECODE);
    }
}

proptest! {
    #[test]
    fn random_json_round_trips_through_c(v in json_value(), piece in 1usize..9) {
        check_round_trip(&v, piece);
    }

    #[test]
    fn hostile_input_never_panics(bytes in prop::collection::vec(any::<u8>(), 0..64), piece in 1usize..9) {
        for format in [BK_DATA_JSON, BK_DATA_XML, BK_DATA_CSV, BK_DATA_BINARY] {
            check_hostile(format, &bytes, piece);
            let mut tagged = b"BKDT\x01\x00".to_vec();
            tagged.extend_from_slice(&bytes);
            check_hostile(format, &tagged, piece);
        }
    }
}
