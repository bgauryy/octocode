use super::{public_key_from_seed, sign, verify};

fn unhex(s: &str) -> Vec<u8> {
    (0..s.len())
        .step_by(2)
        .map(|i| u8::from_str_radix(&s[i..i + 2], 16).unwrap())
        .collect()
}

#[test]
fn rfc8032_test_vectors_1_and_2() {
    // RFC 8032 §7.1 TEST 1 (empty message)
    let seed1: [u8; 32] = unhex("9d61b19deffd5a60ba844af492ec2cc44449c5697b326919703bac031cae7f60")
        .try_into()
        .unwrap();
    let expected_pub1: [u8; 32] =
        unhex("d75a980182b10ab7d54bfed3c964073a0ee172f3daa62325af021a68f707511a")
            .try_into()
            .unwrap();
    let expected_sig1: [u8; 64] = unhex(
        "e5564300c360ac729086e2cc806e828a84877f1eb8e5d974d873e06522490155\
         5fb8821590a33bacc61e39701cf9b46bd25bf5f0595bbe24655141438e7a100b",
    )
    .try_into()
    .unwrap();

    let pub1 = public_key_from_seed(&seed1);
    assert_eq!(pub1, expected_pub1);
    let sig1 = sign(&seed1, b"");
    assert_eq!(sig1, expected_sig1);
    assert!(verify(&pub1, b"", &sig1));
    assert!(!verify(&pub1, b"x", &sig1));

    // RFC 8032 §7.1 TEST 2 (1-byte message 0x72)
    let seed2: [u8; 32] = unhex("4ccd089b28ff96da9db6c346ec114e0f5b8a319f35aba624da8cf6ed4fb8a6fb")
        .try_into()
        .unwrap();
    let expected_pub2: [u8; 32] =
        unhex("3d4017c3e843895a92b70aa74d1b7ebc9c982ccf2ec4968cc0cd55f12af4660c")
            .try_into()
            .unwrap();
    let expected_sig2: [u8; 64] = unhex(
        "92a009a9f0d4cab8720e820b5f642540a2b27b5416503f8fb3762223ebdb69da\
         085ac1e43e15996e458f3613d0f11d8c387b2eaeb4302aeeb00d291612bb0c00",
    )
    .try_into()
    .unwrap();

    let pub2 = public_key_from_seed(&seed2);
    assert_eq!(pub2, expected_pub2);
    let sig2 = sign(&seed2, &[0x72]);
    assert_eq!(sig2, expected_sig2);
    assert!(verify(&pub2, &[0x72], &sig2));

    let mut bad_sig = sig2;
    bad_sig[63] ^= 1;
    assert!(!verify(&pub2, &[0x72], &bad_sig));
}
