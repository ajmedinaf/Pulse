use pulse::protocol::Framer;

#[test]
fn sse_joins_data_lines_and_handles_split_utf8_and_crlf() {
    let source =
        ": keep-alive\r\nevent: message\r\ndata: {\r\ndata: \"é\":1}\r\n\r\ndata: [DONE]\n\n";
    let mut f = Framer::new(true, 4096);
    let mut events = Vec::new();
    for b in source.as_bytes() {
        f.push(&[*b], |e| {
            events.push(String::from_utf8(e.to_vec()).unwrap())
        })
        .unwrap();
    }
    assert_eq!(events, ["{\n\"é\":1}", "[DONE]"]);
}

#[test]
fn ndjson_yields_complete_lines_only_and_bounds_memory() {
    let mut f = Framer::new(false, 10);
    let mut events = Vec::new();
    f.push(b"{}\r", |e| events.push(e.to_vec())).unwrap();
    assert!(events.is_empty());
    f.push(b"\n\n{}\n{", |e| events.push(e.to_vec())).unwrap();
    assert_eq!(events, [b"{}", b"{}"]);
    assert!(f.push(b"0123456789", |_| {}).is_err());
}

#[test]
fn framing_is_independent_of_every_two_way_wire_cut() {
    let events = [
        (
            true,
            "data: {\"text\":\"caf\u{e9} \u{2603}\"}\r\n\r\ndata: [DONE]\n\n",
            vec!["{\"text\":\"caf\u{e9} \u{2603}\"}", "[DONE]"],
        ),
        (
            false,
            "{\"text\":\"caf\u{e9} \u{2603}\"}\r\n{\"done\":true}",
            vec!["{\"text\":\"caf\u{e9} \u{2603}\"}", "{\"done\":true}"],
        ),
    ];
    for (sse, wire, expected) in events {
        let wire = wire.as_bytes();
        for cut in 0..=wire.len() {
            let mut parser = pulse::protocol::Framer::new(sse, 256);
            let mut got = Vec::new();
            let mut emit = |frame: &[u8]| got.push(String::from_utf8(frame.to_vec()).unwrap());
            parser.push(&wire[..cut], &mut emit).unwrap();
            parser.push(&wire[cut..], &mut emit).unwrap();
            parser.finish(&mut emit).unwrap();
            assert_eq!(got, expected, "SSE={sse}, split at {cut}");
        }
    }
}
