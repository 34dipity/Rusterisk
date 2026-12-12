use jiff::Timestamp;

#[cfg(test)]
mod tests;

pub(crate) fn now_millis() -> String {
    format_millis(Timestamp::now())
}

fn format_millis(timestamp: Timestamp) -> String {
    format!("{timestamp:.3}")
}
