use crate::call_records::{CallRecord, Field};
use tokio::sync::mpsc;

#[derive(Default)]
pub(super) struct Resources {
    probe: Option<tokio::sync::watch::Sender<super::ProbeState>>,
    lifetime: Option<mpsc::Receiver<()>>,
}

impl CallRecord for Resources {
    fn empty(&self) -> bool {
        self.lifetime.is_none() && self.probe.is_none()
    }
}

pub(super) const LIFETIME: Field<Resources, mpsc::Receiver<()>> =
    Field::new(|row| &row.lifetime, |row| &mut row.lifetime);

pub(super) const PROBE: Field<Resources, tokio::sync::watch::Sender<super::ProbeState>> =
    Field::new(|row| &row.probe, |row| &mut row.probe);
