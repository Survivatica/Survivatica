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

/// Root compound holding one list named "" nested `levels` deep.
fn nested_lists(levels: usize) -> Vec<u8> {
    let mut bytes = vec![tag_id::COMPOUND, 0, 0, tag_id::LIST, 0, 0];
    for _ in 0..levels {
        bytes.push(tag_id::LIST);
        bytes.extend_from_slice(&1i32.to_be_bytes());
    }
    bytes.push(tag_id::END);
    bytes.extend_from_slice(&0i32.to_be_bytes());
    bytes.push(tag_id::END);
    bytes
}

#[test]
fn deeply_nested_lists_are_an_error_not_a_stack_overflow() {
    assert!(from_bytes(&nested_lists(10)).is_ok());
    assert!(matches!(from_bytes(&nested_lists(100_000)), Err(Error::TooDeep(_))));
}

#[test]
fn list_longer_than_the_data_is_rejected_before_allocating() {
    let mut bytes = vec![tag_id::COMPOUND, 0, 0, tag_id::LIST, 0, 0, tag_id::LONG];
    bytes.extend_from_slice(&i32::MAX.to_be_bytes());
    bytes.extend_from_slice(&[0; 16]);
    assert!(matches!(from_bytes(&bytes), Err(Error::Eof)));
}

#[test]
fn decompression_is_bounded() {
    let mut root = Compound::new();
    root.insert("zeros".into(), Tag::ByteArray(vec![0; 10_000]));
    for c in [Compression::Gzip, Compression::Zlib] {
        let bytes = to_bytes("", &root, c).unwrap();
        assert!(read::decompress(&bytes, 1 << 20).unwrap().is_some());
        assert!(matches!(read::decompress(&bytes, 1000), Err(Error::DecompressedTooLarge(1000))));
    }
    let raw = to_bytes("", &root, Compression::None).unwrap();
    assert!(read::decompress(&raw, 0).unwrap().is_none());
}

#[test]
fn unrepresentable_data_is_an_error_not_a_panic() {
    let mut root = Compound::new();
    root.insert("long".into(), Tag::String("x".repeat(70_000)));
    assert!(matches!(to_bytes("", &root, Compression::None), Err(Error::StringTooLong(70_000))));

    let mut root = Compound::new();
    let mixed = List { element_type: tag_id::INT, items: vec![Tag::Int(1), Tag::Byte(2)] };
    root.insert("mixed".into(), Tag::List(mixed));
    assert!(matches!(
        to_bytes("", &root, Compression::None),
        Err(Error::HeterogeneousList { expected: tag_id::INT, found: tag_id::BYTE })
    ));

    let too_long = i32::MAX as usize + 1;
    assert!(matches!(write::len(&mut Vec::new(), too_long), Err(Error::ArrayTooLong(n)) if n == too_long));
}

#[test]
fn write_file_round_trips_and_leaves_no_temp_file() {
    let dir = std::env::temp_dir().join(format!("litestudio-nbt-test-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("sample.nbt");
    write_file(&path, &sample(), Compression::Gzip).unwrap();
    assert_eq!(read_file(&path).unwrap().1, sample());
    let entries: Vec<_> = std::fs::read_dir(&dir).unwrap().map(|e| e.unwrap().file_name()).collect();
    assert_eq!(entries, [std::ffi::OsString::from("sample.nbt")]);
    std::fs::remove_dir_all(&dir).unwrap();
}
