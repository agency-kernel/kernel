//! What a fake server cannot show: the real address.
use super::*;

#[test]
fn the_real_address_is_hubspots_over_https() {
    assert_eq!(
        HubSpot::new().unwrap().url.to_string(),
        "https://api.hubapi.com/marketing/v3/transactional/single-email/send",
        "THE TOKEN GOES SOMEWHERE ELSE"
    );
}
