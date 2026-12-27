//! What a fake server cannot show: the real addresses.
use super::*;

#[test]
fn the_real_addresses_are_sendgrids_over_https() {
    let s = SendGrid::new().unwrap();
    let at = |eu| s.address(eu).unwrap().to_string();
    assert_eq!(
        (at(true), at(false)),
        (
            "https://api.eu.sendgrid.com/v3/mail/send".into(),
            "https://api.sendgrid.com/v3/mail/send".into()
        ),
        "THE KEY GOES SOMEWHERE ELSE"
    );
}
