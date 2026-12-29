use minerust_protocol::login;
use std::io::ErrorKind;

#[tokio::test]
async fn encryption_request_requires_session_join_and_length_prefixed_bytes() {
    let mut packet = vec![];
    login::request_encryption(&mut packet, &[1, 2, 3], &[4, 5, 6, 7])
        .await
        .unwrap();
    assert_eq!(packet, [12, 1, 0, 3, 1, 2, 3, 4, 4, 5, 6, 7, 1]);
}

#[tokio::test]
async fn response_is_bounded_and_stops_before_the_first_encrypted_byte() {
    let mut wire = &[7, 1, 2, 10, 11, 2, 12, 13, 0xfe, 0xdc][..];
    let response = login::read_encryption_response(&mut wire, 2).await.unwrap();
    assert_eq!(response.secret, [10, 11]);
    assert_eq!(response.token, [12, 13]);
    assert_eq!(wire, [0xfe, 0xdc]);
    for mut bad in [
        &[7, 2, 2, 10, 11, 2, 12, 13][..],
        &[7, 1, 3, 10, 11, 2, 12, 13],
        &[6, 1, 2, 10, 11, 2, 12],
        &[8, 1, 2, 10, 11, 2, 12, 13, 0],
        &[127],
    ] {
        let err = login::read_encryption_response(&mut bad, 2)
            .await
            .err()
            .unwrap();
        assert_eq!(err.kind(), ErrorKind::InvalidData);
    }
}

#[tokio::test]
async fn login_success_encodes_verified_properties_and_strict_flag() {
    let mut packet = vec![];
    let properties = [
        login::Property {
            name: "a".into(),
            value: "b".into(),
            signature: Some("c".into()),
        },
        login::Property {
            name: "d".into(),
            value: "e".into(),
            signature: None,
        },
    ];
    login::success(&mut packet, 7, "X", &properties)
        .await
        .unwrap();
    let mut expected = vec![33, 2];
    expected.extend_from_slice(&7_u128.to_be_bytes());
    expected.extend_from_slice(b"\x01X\x02\x01a\x01b\x01\x01c\x01d\x01e\x00\x01");
    assert_eq!(packet, expected);
}

#[tokio::test]
async fn only_an_empty_acknowledgement_switches_to_configuration() {
    let mut stream = &[1, 3, 1, 0][..];
    login::read_acknowledged(&mut stream).await.unwrap();
    assert_eq!(stream, [1, 0]);
    for mut bytes in [&[1, 0][..], &[2, 3, 0], &[0], &[6]] {
        assert!(login::read_acknowledged(&mut bytes).await.is_err());
    }
}

#[cfg(feature = "server")]
#[tokio::test]
async fn configuration_uses_anonymous_nbt_and_java_modified_utf8() {
    let mut bytes = vec![];
    minerust_protocol::configuration::disconnect(&mut bytes, "a\0🦀")
        .await
        .unwrap();
    assert_eq!(
        bytes,
        b"\x15\x02\x0a\x08\x00\x04text\x00\x09a\xc0\x80\xed\xa0\xbe\xed\xb6\x80\x00"
    );
}
