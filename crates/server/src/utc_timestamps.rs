use jiff::Timestamp;

#[cfg(test)]
mod tests;

pub(crate) fn now_millis() -> String {
    format_millis(Timestamp::now())
}

pub(crate) fn unix_millis() -> i64 {
    Timestamp::now().as_millisecond()
}

fn format_millis(timestamp: Timestamp) -> String {
    format!("{timestamp:.3}")
}
