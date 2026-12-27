//! What a fake server cannot show: the real address.
use super::*;

#[test]
fn the_real_address_is_twilios_over_https() {
    assert_eq!(
        Twilio::new().unwrap().base.to_string(),
        "https://api.twilio.com/",
        "THE TOKEN GOES SOMEWHERE ELSE"
    );
}
