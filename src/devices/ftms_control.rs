//! What an FTMS trainer says back: Control Point responses and Machine Status.
//!
//! A trainer answers every command on the Control Point with an indication, and
//! announces changes it made by itself on Machine Status. Both are optional to
//! listen to as far as Bluetooth is concerned, but a trainer may refuse every
//! command from an app that does not, and one that has lost control otherwise
//! just stops following the workout with nothing said.
//!
//! The decisions live here, away from the radio, so they can be tested without a
//! trainer. `manager.rs` does the reading and writing.

use std::future::Future;
use std::time::{Duration, Instant};

use tokio::sync::mpsc::Receiver;

use crate::devices::ftms::{request_control_command, start_resume_command};

pub const MACHINE_STATUS_UUID: &str = "00002ada-0000-1000-8000-00805f9b34fb";

pub const OP_REQUEST_CONTROL: u8 = 0x00;
pub const OP_SET_TARGET_POWER: u8 = 0x05;
pub const OP_START_RESUME: u8 = 0x07;
pub const OP_SET_SIMULATION: u8 = 0x11;
const OP_RESPONSE: u8 = 0x80;

/// How long to wait for the answer to one handshake command.
pub const REPLY_TIMEOUT: Duration = Duration::from_secs(1);
/// The least time between two attempts to take control back. Another app that
/// wants the trainer as well would otherwise be fought for it every second.
pub const RETAKE_INTERVAL: Duration = Duration::from_secs(5);
/// Failed commands in a row before the rider is told. One can be a hiccup.
const FAILURES_BEFORE_WARNING: u32 = 3;

pub const WARN_NO_CONTROL: &str =
    "The trainer refused control. Close any other app connected to it.";
const WARN_NO_ERG: &str = "This trainer can't hold a power target";
const WARN_NO_SIM: &str = "This trainer can't simulate gradients";
const WARN_FAILING: &str = "The trainer isn't following resistance changes";

/// The result code in a Control Point response.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ControlResult {
    Success,
    NotSupported,
    InvalidParameter,
    Failed,
    NotPermitted,
    /// A code the specification reserves.
    Other(u8),
}

/// A change the trainer announced on Machine Status.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MachineStatus {
    Reset,
    StoppedByUser,
    PausedByUser,
    StoppedBySafetyKey,
    StartedByUser,
    ControlLost,
    /// Everything that needs no reaction, such as an echo of a new target.
    Other(u8),
}

/// One message from the trainer about being controlled.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ControlMessage {
    Response { opcode: u8, result: ControlResult },
    Status(MachineStatus),
}

/// Parse a Control Point indication: `0x80`, the command answered, the result.
///
/// Returns `None` for a short packet or one that is not a response.
pub fn parse_control_response(data: &[u8]) -> Option<ControlMessage> {
    let &[OP_RESPONSE, opcode, code, ..] = data else {
        return None;
    };
    let result = match code {
        0x01 => ControlResult::Success,
        0x02 => ControlResult::NotSupported,
        0x03 => ControlResult::InvalidParameter,
        0x04 => ControlResult::Failed,
        0x05 => ControlResult::NotPermitted,
        other => ControlResult::Other(other),
    };
    Some(ControlMessage::Response { opcode, result })
}

/// Parse a Machine Status notification.
///
/// Returns `None` for an empty packet, or a stop that does not say which kind.
pub fn parse_machine_status(data: &[u8]) -> Option<ControlMessage> {
    let status = match *data.first()? {
        0x01 => MachineStatus::Reset,
        0x02 => match *data.get(1)? {
            0x02 => MachineStatus::PausedByUser,
            _ => MachineStatus::StoppedByUser,
        },
        0x03 => MachineStatus::StoppedBySafetyKey,
        0x04 => MachineStatus::StartedByUser,
        0xFF => MachineStatus::ControlLost,
        other => MachineStatus::Other(other),
    };
    Some(ControlMessage::Status(status))
}

/// What to do about a message from the trainer.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ControlAction {
    None,
    /// Control is gone: ask for it again. The next target follows by itself,
    /// since both players repeat theirs.
    Retake,
    /// Tell the rider.
    Warn(&'static str),
}

/// How asking for control ended.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Handshake {
    Granted,
    Refused,
    /// The command was sent and nothing came back. Some trainers obey without
    /// ever answering, so this is not treated as a refusal.
    Unanswered,
}

/// Follows one trainer connection and decides when to act on what it says.
#[derive(Debug, Default)]
pub struct ControlMonitor {
    last_retake: Option<Instant>,
    failures: u32,
    warned_control: bool,
    warned_erg: bool,
    warned_sim: bool,
    warned_failing: bool,
}

impl ControlMonitor {
    /// Decide what `message`, arriving at `now`, calls for.
    pub fn on_message(&mut self, message: ControlMessage, now: Instant) -> ControlAction {
        match message {
            ControlMessage::Status(MachineStatus::ControlLost | MachineStatus::Reset) => {
                self.retake(now)
            }
            ControlMessage::Status(_) => ControlAction::None,
            ControlMessage::Response { opcode, result } => self.on_response(opcode, result, now),
        }
    }

    fn on_response(&mut self, opcode: u8, result: ControlResult, now: Instant) -> ControlAction {
        let is_target = matches!(opcode, OP_SET_TARGET_POWER | OP_SET_SIMULATION);
        match result {
            ControlResult::Success if is_target => {
                self.failures = 0;
                self.warned_control = false;
                self.warned_failing = false;
                ControlAction::None
            }
            ControlResult::NotPermitted => self.retake(now),
            ControlResult::NotSupported if opcode == OP_SET_TARGET_POWER => {
                warn_once(&mut self.warned_erg, WARN_NO_ERG)
            }
            ControlResult::NotSupported if opcode == OP_SET_SIMULATION => {
                warn_once(&mut self.warned_sim, WARN_NO_SIM)
            }
            ControlResult::Failed if is_target => {
                self.failures += 1;
                if self.failures >= FAILURES_BEFORE_WARNING {
                    warn_once(&mut self.warned_failing, WARN_FAILING)
                } else {
                    ControlAction::None
                }
            }
            // An invalid parameter is one target outside the trainer's range, such
            // as a descent on a trainer that only climbs. The next may be fine.
            _ => ControlAction::None,
        }
    }

    fn retake(&mut self, now: Instant) -> ControlAction {
        let too_soon = self
            .last_retake
            .is_some_and(|at| now.saturating_duration_since(at) < RETAKE_INTERVAL);
        if too_soon {
            return ControlAction::None;
        }
        self.last_retake = Some(now);
        ControlAction::Retake
    }

    /// Record how a handshake ended, returning a warning the rider has not had
    /// yet. A refusal is announced once, until the trainer obeys again.
    ///
    /// The D500 announces a reset of its own when asked for control. Counting
    /// the handshake as the last retake keeps that from asking again, for ever.
    pub fn on_handshake(&mut self, outcome: Handshake, now: Instant) -> Option<&'static str> {
        self.last_retake = Some(now);
        if outcome != Handshake::Refused || self.warned_control {
            return None;
        }
        self.warned_control = true;
        Some(WARN_NO_CONTROL)
    }
}

fn warn_once(warned: &mut bool, message: &'static str) -> ControlAction {
    if std::mem::replace(warned, true) {
        ControlAction::None
    } else {
        ControlAction::Warn(message)
    }
}

/// Ask for control, then put the machine in its started state so that it honours
/// targets (see [`start_resume_command`]).
///
/// The trainer handles one command at a time, so each waits for its answer, or
/// for `timeout`. The trainer's refusal to start is only logged: one already
/// started may refuse, and follows targets all the same.
pub async fn take_control<W, F, E>(
    write: W,
    replies: &mut Receiver<ControlMessage>,
    timeout: Duration,
) -> Handshake
where
    W: Fn(Vec<u8>) -> F,
    F: Future<Output = Result<(), E>>,
    E: std::fmt::Display,
{
    // Answers to commands from before this handshake would be taken for its own.
    while replies.try_recv().is_ok() {}

    if let Err(e) = write(request_control_command()).await {
        tracing::warn!("Trainer rejected the request for control: {e}");
        return Handshake::Refused;
    }
    let outcome = match reply_to(OP_REQUEST_CONTROL, replies, timeout).await {
        Some(ControlResult::Success) => Handshake::Granted,
        Some(result) => {
            tracing::warn!("Trainer refused control: {result:?}");
            return Handshake::Refused;
        }
        None => {
            tracing::warn!("Trainer did not answer the request for control");
            Handshake::Unanswered
        }
    };

    if let Err(e) = write(start_resume_command()).await {
        tracing::warn!("Trainer rejected the start command: {e}");
        return outcome;
    }
    match reply_to(OP_START_RESUME, replies, timeout).await {
        Some(ControlResult::Success) => tracing::info!("Trainer control: {outcome:?}, started"),
        other => tracing::warn!("Trainer control: {outcome:?}, start answered {other:?}"),
    }
    outcome
}

/// The result of the command `wanted`, skipping anything else that arrives, or
/// `None` when nothing comes within `timeout`.
async fn reply_to(
    wanted: u8,
    replies: &mut Receiver<ControlMessage>,
    timeout: Duration,
) -> Option<ControlResult> {
    tokio::time::timeout(timeout, async {
        while let Some(message) = replies.recv().await {
            match message {
                ControlMessage::Response { opcode, result } if opcode == wanted => {
                    return Some(result)
                }
                other => tracing::debug!("Trainer, during handshake: {other:?}"),
            }
        }
        None
    })
    .await
    .ok()
    .flatten()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::RefCell;
    use tokio::sync::mpsc::channel;

    fn response(opcode: u8, result: ControlResult) -> ControlMessage {
        ControlMessage::Response { opcode, result }
    }

    // ── parsing ──────────────────────────────────────────────────────────────

    #[test]
    fn should_parse_every_result_code() {
        for (code, result) in [
            (0x01, ControlResult::Success),
            (0x02, ControlResult::NotSupported),
            (0x03, ControlResult::InvalidParameter),
            (0x04, ControlResult::Failed),
            (0x05, ControlResult::NotPermitted),
            (0x06, ControlResult::Other(6)),
        ] {
            assert_eq!(
                parse_control_response(&[0x80, 0x05, code]),
                Some(response(0x05, result))
            );
        }
    }

    #[test]
    fn should_reject_a_malformed_response() {
        assert_eq!(parse_control_response(&[]), None);
        assert_eq!(parse_control_response(&[0x80, 0x05]), None);
        assert_eq!(parse_control_response(&[0x05, 0x05, 0x01]), None);
    }

    #[test]
    fn should_parse_machine_status() {
        for (data, status) in [
            (&[0x01][..], MachineStatus::Reset),
            (&[0x02, 0x01], MachineStatus::StoppedByUser),
            (&[0x02, 0x02], MachineStatus::PausedByUser),
            (&[0x03], MachineStatus::StoppedBySafetyKey),
            (&[0x04], MachineStatus::StartedByUser),
            (&[0x08, 0xC8, 0x00], MachineStatus::Other(0x08)),
            (&[0xFF], MachineStatus::ControlLost),
        ] {
            assert_eq!(
                parse_machine_status(data),
                Some(ControlMessage::Status(status))
            );
        }
    }

    #[test]
    fn should_reject_a_truncated_status() {
        assert_eq!(parse_machine_status(&[]), None);
        assert_eq!(parse_machine_status(&[0x02]), None);
    }

    // ── decisions ────────────────────────────────────────────────────────────

    #[test]
    fn should_retake_control_when_it_is_lost() {
        let now = Instant::now();
        for lost in [
            ControlMessage::Status(MachineStatus::ControlLost),
            ControlMessage::Status(MachineStatus::Reset),
            response(OP_SET_TARGET_POWER, ControlResult::NotPermitted),
        ] {
            let mut monitor = ControlMonitor::default();
            assert_eq!(monitor.on_message(lost, now), ControlAction::Retake);
        }
    }

    #[test]
    fn should_wait_five_seconds_between_retakes() {
        let mut monitor = ControlMonitor::default();
        let start = Instant::now();
        let refused = response(OP_SET_TARGET_POWER, ControlResult::NotPermitted);
        assert_eq!(monitor.on_message(refused, start), ControlAction::Retake);
        assert_eq!(
            monitor.on_message(refused, start + Duration::from_millis(4999)),
            ControlAction::None
        );
        assert_eq!(
            monitor.on_message(refused, start + Duration::from_secs(5)),
            ControlAction::Retake
        );
    }

    #[test]
    fn should_not_answer_the_reset_a_handshake_causes() {
        let mut monitor = ControlMonitor::default();
        let now = Instant::now();
        monitor.on_handshake(Handshake::Granted, now);
        let reset = ControlMessage::Status(MachineStatus::Reset);
        assert_eq!(monitor.on_message(reset, now), ControlAction::None);
        assert_eq!(
            monitor.on_message(reset, now + RETAKE_INTERVAL),
            ControlAction::Retake
        );
    }

    #[test]
    fn should_warn_once_about_each_unsupported_mode() {
        let mut monitor = ControlMonitor::default();
        let now = Instant::now();
        for (opcode, text) in [
            (OP_SET_TARGET_POWER, WARN_NO_ERG),
            (OP_SET_SIMULATION, WARN_NO_SIM),
        ] {
            let message = response(opcode, ControlResult::NotSupported);
            assert_eq!(monitor.on_message(message, now), ControlAction::Warn(text));
            assert_eq!(monitor.on_message(message, now), ControlAction::None);
        }
    }

    #[test]
    fn should_warn_on_the_third_failure_in_a_row() {
        let mut monitor = ControlMonitor::default();
        let now = Instant::now();
        let failed = response(OP_SET_TARGET_POWER, ControlResult::Failed);
        let worked = response(OP_SET_TARGET_POWER, ControlResult::Success);
        for message in [failed, failed, worked, failed, failed] {
            assert_eq!(monitor.on_message(message, now), ControlAction::None);
        }
        assert_eq!(
            monitor.on_message(failed, now),
            ControlAction::Warn(WARN_FAILING)
        );
        assert_eq!(monitor.on_message(failed, now), ControlAction::None);
    }

    #[test]
    fn should_stay_quiet_about_a_target_out_of_range() {
        let mut monitor = ControlMonitor::default();
        let message = response(OP_SET_SIMULATION, ControlResult::InvalidParameter);
        for _ in 0..10 {
            assert_eq!(
                monitor.on_message(message, Instant::now()),
                ControlAction::None
            );
        }
    }

    #[test]
    fn should_announce_a_refusal_again_only_after_the_trainer_obeyed() {
        let mut monitor = ControlMonitor::default();
        assert_eq!(
            monitor.on_handshake(Handshake::Granted, Instant::now()),
            None
        );
        assert_eq!(
            monitor.on_handshake(Handshake::Unanswered, Instant::now()),
            None
        );
        assert_eq!(
            monitor.on_handshake(Handshake::Refused, Instant::now()),
            Some(WARN_NO_CONTROL)
        );
        assert_eq!(
            monitor.on_handshake(Handshake::Refused, Instant::now()),
            None
        );
        monitor.on_message(
            response(OP_SET_TARGET_POWER, ControlResult::Success),
            Instant::now(),
        );
        assert_eq!(
            monitor.on_handshake(Handshake::Refused, Instant::now()),
            Some(WARN_NO_CONTROL)
        );
    }

    // ── handshake ────────────────────────────────────────────────────────────

    /// Run the handshake against a trainer that answers each command with the
    /// next of `answers`, returning the outcome and the commands it was sent.
    async fn handshake_with(answers: Vec<Option<ControlMessage>>) -> (Handshake, Vec<u8>) {
        let (tx, mut rx) = channel(8);
        // Left over from an earlier command: must not count as the answer.
        tx.try_send(response(OP_REQUEST_CONTROL, ControlResult::NotPermitted))
            .unwrap();
        let sent = RefCell::new(Vec::new());
        let answers = RefCell::new(answers.into_iter());
        let outcome = take_control(
            |cmd: Vec<u8>| {
                sent.borrow_mut().push(cmd[0]);
                if let Some(Some(answer)) = answers.borrow_mut().next() {
                    tx.try_send(ControlMessage::Status(MachineStatus::StartedByUser))
                        .unwrap();
                    tx.try_send(answer).unwrap();
                }
                std::future::ready(Ok::<(), String>(()))
            },
            &mut rx,
            Duration::from_millis(20),
        )
        .await;
        let sent = sent.into_inner();
        (outcome, sent)
    }

    #[tokio::test]
    async fn should_start_the_trainer_once_control_is_granted() {
        let result = handshake_with(vec![
            Some(response(OP_REQUEST_CONTROL, ControlResult::Success)),
            Some(response(OP_START_RESUME, ControlResult::Success)),
        ])
        .await;
        assert_eq!(
            result,
            (
                Handshake::Granted,
                vec![OP_REQUEST_CONTROL, OP_START_RESUME]
            )
        );
    }

    #[tokio::test]
    async fn should_not_start_a_trainer_that_refused_control() {
        let refusal = response(OP_REQUEST_CONTROL, ControlResult::NotPermitted);
        let result = handshake_with(vec![Some(refusal)]).await;
        assert_eq!(result, (Handshake::Refused, vec![OP_REQUEST_CONTROL]));
    }

    #[tokio::test]
    async fn should_still_start_a_trainer_that_never_answers() {
        let result = handshake_with(vec![None, None]).await;
        assert_eq!(
            result,
            (
                Handshake::Unanswered,
                vec![OP_REQUEST_CONTROL, OP_START_RESUME]
            )
        );
    }

    #[tokio::test]
    async fn should_call_a_rejected_write_a_refusal() {
        let (_tx, mut rx) = channel(1);
        let outcome = take_control(
            |_| std::future::ready(Err("not allowed")),
            &mut rx,
            Duration::from_millis(20),
        )
        .await;
        assert_eq!(outcome, Handshake::Refused);
    }
}
