//! Calendar dates and UTC timestamps used by policy checks and release receipts.

use time::{
    Date, OffsetDateTime, format_description::well_known::Rfc3339, macros::format_description,
};

pub(super) fn parse_date(value: &str) -> Result<Date, time::error::Parse> {
    Date::parse(value, format_description!("[year]-[month]-[day]"))
}

pub(super) fn today() -> Date {
    OffsetDateTime::now_utc().date()
}

pub(super) fn timestamp() -> Result<String, time::error::Format> {
    OffsetDateTime::now_utc().format(&Rfc3339)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn policy_dates_validate_the_calendar() -> anyhow::Result<()> {
        assert_eq!(
            parse_date("2024-02-29")?,
            time::macros::date!(2024 - 02 - 29)
        );
        for invalid in ["2025-02-29", "2024-13-01", "2024-03-00", "2024-03-01Z"] {
            assert!(parse_date(invalid).is_err(), "{invalid}");
        }
        Ok(())
    }

    #[test]
    fn generated_receipt_timestamp_is_utc() -> anyhow::Result<()> {
        let generated = OffsetDateTime::parse(&timestamp()?, &Rfc3339)?;
        assert_eq!(generated.offset(), time::UtcOffset::UTC);
        Ok(())
    }
}
