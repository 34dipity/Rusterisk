use super::{
    dialog::{Dialog, MatchError, Usage},
    notify::{self, Notification, Provisional, Status},
    owners::{self, Pending, State, Subscription},
    request::{self, TransferTarget},
    AttendedDialogRefer, AttendedRefer, BlindRefer, DialogRefer, ReferError, ReferFailure,
    ReferKey, ReferProgress,
};
use crate::{
    response, Datagram, DatagramOrigin, Engine, Output, RequestIdentity, SignalingRoute, SipError,
    SipEvent,
};
use rsipstack::sip::{headers::untyped::ToTypedHeader, HeadersExt, Request};
use rusterisk_core::{
    AdmissionStatus, TransferAdmission, TransferNotice, TransferReply, TransferReport,
    TransferSchedule,
};

fn empty() -> Output {
    Output {
        datagrams: Vec::new(),
        events: Vec::new(),
    }
}

impl Engine {
    pub(crate) fn receive_refer(
        &mut self,
        identity: RequestIdentity,
        request: Request,
        route: SignalingRoute,
        now: u64,
    ) -> Result<Output, SipError> {
        if let Some((&key, _)) = self
            .refers
            .pending
            .iter()
            .find(|(_, pending)| pending.identity == identity)
        {
            return self.pending_refer_reply(key, now);
        }
        let context = match self.incoming_refer_dialog(&request, route) {
            Err(MatchError::Missing) => self.outgoing_refer_dialog(&request, route),
            context => context,
        };
        let dialog = match context {
            Ok(dialog) => dialog,
            Err(MatchError::Missing) => {
                let (code, phrase) = if request.to_header()?.typed()?.tag().is_some() {
                    (481, "Call/Transaction Does Not Exist")
                } else {
                    (501, "Not Implemented")
                };
                return Ok(Output::response(
                    route,
                    self.render_response(&request, code, phrase, "", "")?,
                ));
            }
            Err(MatchError::Rejected(code, phrase)) => {
                return Ok(Output::response(
                    route,
                    response(&request, code, phrase, "", "")?,
                ))
            }
            Err(MatchError::Packet(error)) => return Err(error),
        };
        let rejection = match dialog.usage {
            Usage::Ended => Some((481, "Call/Transaction Does Not Exist")),
            Usage::Active if !dialog.authority.allow_transfer => Some((603, "Decline")),
            Usage::Active => None,
        };
        if let Some((code, phrase)) = rejection {
            let bytes = response(&request, code, phrase, "", "")?;
            return self.cache_reply(identity, request, route, now, bytes, Vec::new());
        }
        let target = match request::parse_transfer(&request) {
            Ok(target) => target,
            Err(error) => {
                let (code, phrase) = match error {
                    ReferError::Invalid => (400, "Bad Request"),
                    ReferError::Unsupported => (501, "Not Implemented"),
                    ReferError::Capacity => (503, "Service Unavailable"),
                };
                let bytes = response(&request, code, phrase, "", "")?;
                return self.cache_reply(identity, request, route, now, bytes, Vec::new());
            }
        };
        if matches!(&target.target, TransferTarget::Attended(_))
            && (dialog.security == crate::transport::UriSecurity::Sips
                || matches!(target.uri.scheme, Some(rsipstack::sip::uri::Scheme::Sips)))
        {
            let bytes = response(&request, 501, "Not Implemented", "", "")?;
            return self.cache_reply(identity, request, route, now, bytes, Vec::new());
        }
        let Some(admission) =
            TransferAdmission::start(now).filter(|_| self.refers.len() < owners::CAPACITY)
        else {
            let bytes = response(&request, 503, "Service Unavailable", "", "")?;
            return self.cache_reply(identity, request, route, now, bytes, Vec::new());
        };
        self.serial = self.serial.checked_add(1).ok_or(SipError::Capacity)?;
        let key = ReferKey(self.serial);
        let sequence = request.cseq_header()?.typed()?.seq;
        let subscription = target.subscription;
        let event = match target.target {
            TransferTarget::Blind(extension) => SipEvent::BlindTransferRequested {
                id: dialog.id.clone(),
                generation: dialog.generation,
                refer: DialogRefer {
                    key,
                    target: BlindRefer {
                        extension,
                        subscription,
                    },
                    authority: dialog.authority.clone(),
                },
            },
            TransferTarget::Attended(replaces) => SipEvent::AttendedTransferRequested {
                id: dialog.id.clone(),
                generation: dialog.generation,
                refer: AttendedDialogRefer {
                    key,
                    target: AttendedRefer {
                        uri: target.uri,
                        replaces,
                        subscription,
                    },
                    authority: dialog.authority.clone(),
                },
            },
        };
        let output = Output {
            datagrams: Vec::new(),
            events: [event].into_iter().collect(),
        };
        self.refers.pending.insert(
            key,
            Pending {
                dialog,
                request,
                identity,
                subscription,
                sequence,
                admission,
                trying: None,
            },
        );
        Ok(output)
    }

    fn pending_refer_reply(&mut self, key: ReferKey, now: u64) -> Result<Output, SipError> {
        let pending = self
            .refers
            .pending
            .get_mut(&key)
            .ok_or(SipError::InvalidPacket)?;
        match pending.admission.status(now) {
            AdmissionStatus::Expired => self.refer_progress_inner(
                key,
                ReferProgress::Rejected(ReferFailure::Unavailable),
                now,
            ),
            AdmissionStatus::Waiting => Ok(empty()),
            AdmissionStatus::Trying { delay_ms } => Self::pending_trying(key, pending, delay_ms),
        }
    }

    fn pending_trying(
        key: ReferKey,
        pending: &mut Pending,
        delay_ms: u64,
    ) -> Result<Output, SipError> {
        let bytes = match &pending.trying {
            None => {
                let bytes = crate::trying_response(&pending.request, delay_ms)?;
                pending.trying = Some(bytes.clone());
                bytes
            }
            Some(bytes) => bytes.clone(),
        };
        let mut packet = Datagram::on_route(pending.dialog.route, bytes);
        packet.origin = DatagramOrigin::Refer(key);
        Ok(Output {
            datagrams: [packet].into_iter().collect(),
            events: Vec::new(),
        })
    }

    pub fn refer_progress(
        &mut self,
        key: ReferKey,
        progress: ReferProgress,
        now: u64,
    ) -> Result<Output, SipError> {
        let output = self.refer_progress_inner(key, progress, now)?;
        self.track_output(&output, now)?;
        Ok(output)
    }

    fn refer_progress_inner(
        &mut self,
        key: ReferKey,
        progress: ReferProgress,
        now: u64,
    ) -> Result<Output, SipError> {
        let transaction = self
            .refers
            .pending
            .get(&key)
            .map(|owner| owner.identity.clone());
        let output = self.advance_refer(key, progress, now);
        if let Some(transaction) = transaction {
            if let Some(cached) = self.cache.get_mut(&transaction) {
                cached.origin = DatagramOrigin::Refer(key);
            }
        }
        let mut output = output?;
        for packet in &mut output.datagrams {
            packet.origin = DatagramOrigin::Refer(key);
        }
        Ok(output)
    }

    fn advance_refer(
        &mut self,
        key: ReferKey,
        progress: ReferProgress,
        now: u64,
    ) -> Result<Output, SipError> {
        let mut output = empty();
        if let Some(mut pending) = self.refers.pending.remove(&key) {
            let status = pending.admission.status(now);
            let reply = if status == AdmissionStatus::Expired {
                TransferReply::Refuse(ReferFailure::Unavailable)
            } else {
                progress.reply(pending.subscription)
            };
            match reply {
                TransferReply::Wait => {
                    let reply = match status {
                        AdmissionStatus::Trying { delay_ms } if pending.trying.is_none() => {
                            Self::pending_trying(key, &mut pending, delay_ms)
                        }
                        AdmissionStatus::Trying { .. }
                        | AdmissionStatus::Waiting
                        | AdmissionStatus::Expired => Ok(output),
                    };
                    self.refers.pending.insert(key, pending);
                    return reply;
                }
                TransferReply::Refuse(failure) => {
                    return self.complete_pending(key, pending, failure.refer_response(), "", now);
                }
                TransferReply::Accept => {
                    let extra = format!(
                        "Contact: {}\r\nRefer-Sub: false\r\n",
                        pending.dialog.contact
                    );
                    return self.complete_pending(key, pending, (200, "OK"), &extra, now);
                }
                TransferReply::Subscribe => {}
            }
            let Some(schedule) = TransferSchedule::start(now, owners::LIFETIME_SECONDS) else {
                self.refers.pending.insert(key, pending);
                return Err(SipError::Capacity);
            };
            let notification = Notification {
                refer_sequence: pending.sequence,
                status: Status::Provisional(Provisional::Trying),
                state: notify::State::Active {
                    remaining: owners::LIFETIME_SECONDS,
                },
            };
            let packet = match self.refer_notification(key, &pending.dialog, notification) {
                Ok(packet) => packet,
                Err(error) => {
                    self.refers.pending.insert(key, pending);
                    return Err(error);
                }
            };
            let bytes = response(
                &pending.request,
                200,
                "OK",
                &format!("Contact: {}\r\n", pending.dialog.contact),
                "",
            )?;
            let owner = Subscription {
                dialog: pending.dialog,
                sequence: pending.sequence,
                state: State::Active(schedule),
            };
            output = self.cache_reply(
                pending.identity,
                pending.request,
                owner.dialog.route,
                now,
                bytes,
                Vec::new(),
            )?;
            output.datagrams.push(packet);
            self.refers.subscriptions.insert(key, owner);
        }
        let Some(mut owner) = self.refers.subscriptions.remove(&key) else {
            return Ok(output);
        };
        let report = progress.report(owner.dialog.authority.tracking);
        let updated = self.update_refer(key, &mut owner, report, now);
        self.refers.subscriptions.insert(key, owner);
        output.datagrams.extend(updated?);
        Ok(output)
    }

    fn complete_pending(
        &mut self,
        key: ReferKey,
        pending: Pending,
        status: (u16, &str),
        extra: &str,
        now: u64,
    ) -> Result<Output, SipError> {
        let bytes = response(&pending.request, status.0, status.1, extra, "")?;
        self.cache_reply(
            pending.identity,
            pending.request,
            pending.dialog.route,
            now,
            bytes,
            [SipEvent::ReferSubscriptionEnded { refer: key }]
                .into_iter()
                .collect(),
        )
    }

    pub(super) fn refer_notification(
        &mut self,
        key: ReferKey,
        dialog: &Dialog,
        notification: Notification,
    ) -> Result<Datagram, SipError> {
        self.refer_notification_to(key, dialog, notification, None)
    }

    pub(super) fn refer_notification_to(
        &mut self,
        key: ReferKey,
        dialog: &Dialog,
        notification: Notification,
        target: Option<&super::dialog::Target>,
    ) -> Result<Datagram, SipError> {
        let mut packet = if let Some(packet) = self.incoming_notify(
            &dialog.id,
            dialog.generation,
            &dialog.contact,
            notification,
            target,
        )? {
            packet
        } else {
            self.outgoing_notify(
                &dialog.id,
                dialog.generation,
                &dialog.contact,
                notification,
                target,
            )?
            .ok_or(SipError::InvalidPacket)?
        };
        packet.origin = DatagramOrigin::Refer(key);
        Ok(packet)
    }

    fn update_refer(
        &mut self,
        key: ReferKey,
        owner: &mut Subscription,
        report: TransferReport<ReferFailure>,
        now: u64,
    ) -> Result<Option<Datagram>, SipError> {
        let State::Active(schedule) = owner.state else {
            return Ok(None);
        };
        let status = match schedule.advance(now, report) {
            TransferNotice::Wait(next) => {
                owner.state = State::Active(next);
                return Ok(None);
            }
            TransferNotice::Ringing { next, remaining_ms } => {
                let remaining = remaining_ms
                    .div_ceil(1000)
                    .try_into()
                    .map_err(|_| SipError::Capacity)?;
                let packet = self.refer_notification(
                    key,
                    &owner.dialog,
                    Notification {
                        refer_sequence: owner.sequence,
                        status: Status::Provisional(Provisional::Ringing),
                        state: notify::State::Active { remaining },
                    },
                )?;
                owner.state = State::Active(next);
                return Ok(Some(packet));
            }
            TransferNotice::Succeeded => Status::Succeeded,
            TransferNotice::Failed(failure) => Status::Failed(failure),
            TransferNotice::Expired(current) => Status::Provisional(current),
        };
        let deadline = now
            .checked_add(owners::TRANSACTION)
            .ok_or(SipError::Capacity)?;
        let packet = self.refer_notification(
            key,
            &owner.dialog,
            Notification {
                refer_sequence: owner.sequence,
                status,
                state: notify::State::Terminated,
            },
        )?;
        let sequence = notification_sequence(&packet)?;
        owner.state = State::Terminal { deadline, sequence };
        Ok(Some(packet))
    }

    pub(crate) fn refer_tick(&mut self, now: u64) -> Result<Output, SipError> {
        let mut output = empty();
        let pending: Vec<_> = self
            .refers
            .pending
            .iter()
            .filter_map(|(key, owner)| (owner.wake() <= now).then_some(*key))
            .collect();
        for key in pending {
            let reply = self.pending_refer_reply(key, now)?;
            output.datagrams.extend(reply.datagrams);
            output.events.extend(reply.events);
        }
        let keys: Vec<_> = self.refers.subscriptions.keys().copied().collect();
        for key in keys {
            let Some(mut owner) = self.refers.subscriptions.remove(&key) else {
                continue;
            };
            if matches!(owner.state, State::Terminal { deadline, .. } if deadline <= now) {
                output
                    .events
                    .push(SipEvent::ReferSubscriptionEnded { refer: key });
                continue;
            }
            let updated = self.update_refer(key, &mut owner, TransferReport::Unchanged, now);
            self.refers.subscriptions.insert(key, owner);
            output.datagrams.extend(updated?);
        }
        Ok(output)
    }

    pub(crate) fn refer_receipt(
        &mut self,
        receipt: crate::transactions::NotificationReceipt,
    ) -> Output {
        use crate::transactions::NotificationOutcome;
        let mut output = empty();
        let matched = self.refers.subscriptions.iter().find_map(|(key, owner)| {
            if owner.dialog.route != receipt.route || owner.dialog.wire != receipt.notification.dialog || owner.sequence != receipt.notification.refer { return None; }
            let terminal = matches!(owner.state, State::Terminal { sequence, .. } if sequence == receipt.notification.sequence);
            let ended = match receipt.outcome {
                NotificationOutcome::Timeout => true,
                NotificationOutcome::Response(code) => terminal || matches!(code, 404 | 405 | 410 | 416 | 480..=485 | 489 | 501 | 604),
            };
            ended.then_some(*key)
        });
        if let Some(key) = matched {
            self.refers.subscriptions.remove(&key);
            self.transactions
                .cancel_notification(&receipt.notification, receipt.route);
            output
                .events
                .push(SipEvent::ReferSubscriptionEnded { refer: key });
        }
        output
    }
}

pub(super) fn notification_sequence(packet: &Datagram) -> Result<u32, SipError> {
    match rsipstack::sip::SipMessage::try_from(packet.bytes.as_slice())? {
        rsipstack::sip::SipMessage::Request(request)
            if request.method == rsipstack::sip::Method::Notify =>
        {
            Ok(request.cseq_header()?.typed()?.seq)
        }
        rsipstack::sip::SipMessage::Request(_) | rsipstack::sip::SipMessage::Response(_) => {
            Err(SipError::InvalidPacket)
        }
    }
}
