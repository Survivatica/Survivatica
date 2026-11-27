use super::*;

fn sample() -> Compound {
    let mut inner = Compound::new();
    inner.insert("x".into(), Tag::Int(-7));
    inner.insert("name".into(), Tag::String("minecraft:oak_sign".into()));
    let mut root = Compound::new();
    root.insert("b".into(), Tag::Byte(-1));
    root.insert("s".into(), Tag::Short(300));
    root.insert("l".into(), Tag::Long(i64::MIN));
    root.insert("f".into(), Tag::Float(1.5));
    root.insert("d".into(), Tag::Double(-2.25));
    root.insert("ba".into(), Tag::ByteArray(vec![1, -2, 3]));
    root.insert("ia".into(), Tag::IntArray(vec![i32::MAX, -1]));
    root.insert("la".into(), Tag::LongArray(vec![1, -1, i64::MAX]));
    root.insert("weird".into(), Tag::String("nul\0 and 😀".into()));
    root.insert("empty".into(), Tag::List(List::new(tag_id::COMPOUND)));
    root.insert("list".into(), Tag::List(List::of_compounds([inner.clone(), inner])));
    root
}

#[test]
fn round_trip_all_compressions() {
    let root = sample();
    for c in [Compression::None, Compression::Gzip, Compression::Zlib] {
        let bytes = to_bytes("", &root, c).unwrap();
        let (name, back) = from_bytes(&bytes).unwrap();
        assert_eq!(name, "");
        assert_eq!(back, root, "{c:?}");
        // insertion order preserved
        assert_eq!(back.keys().collect::<Vec<_>>(), root.keys().collect::<Vec<_>>());
    }
}

#[test]
fn modified_utf8_nul_and_supplementary() {
    let mut out = Vec::new();
    mutf8::encode("a\0😀", &mut out);
    assert_eq!(&out[..3], &[b'a', 0xC0, 0x80]);
    assert_eq!(out.len(), 1 + 2 + 6, "emoji is two 3-byte surrogates");
    assert_eq!(mutf8::decode(&out).unwrap(), "a\0😀");
}

#[test]
fn truncated_input_is_an_error_not_a_panic() {
    let bytes = to_bytes("", &sample(), Compression::None).unwrap();
    for cut in [1, 5, 20, bytes.len() / 2, bytes.len() - 1] {
        assert!(from_bytes(&bytes[..cut]).is_err());
    }
}

#[test]
fn rejects_non_compound_root() {
    assert!(matches!(from_bytes(&[tag_id::INT, 0, 0, 0, 0, 0, 1]), Err(Error::RootNotCompound(3))));
}

#[test]
fn typed_accessors() {
    let root = sample();
    assert_eq!(root.int("s").unwrap(), 300);
    assert_eq!(root.float("d").unwrap(), -2.25);
    assert!(matches!(root.string("missing"), Err(Error::MissingKey(_))));
    assert!(matches!(root.string("s"), Err(Error::WrongType(..))));
    assert_eq!(root.list("list").unwrap().compounds().count(), 2);
}
