//! `GET /api/v1/history` (change `m4-session-history`, design D6): the last sessions in three
//! columns, newest first. 50 rows at their widest are 1,700 B, so one answer and no pages.

use evse_core::energy::ClosedSession;
use serde::{Serialize, Serializer};

use crate::render::{self, BufferFull, Reply};

#[derive(Serialize)]
struct HistoryDoc<'a> {
    started_at_s: Column<'a>,
    charge_time_s: Column<'a>,
    energy_wh: Column<'a>,
}

/// One member of every row; `None` renders as null.
struct Column<'a>(&'a [ClosedSession], fn(&ClosedSession) -> Option<u32>);

impl Serialize for Column<'_> {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.collect_seq(self.0.iter().map(self.1))
    }
}

/// `rows` as `ConfigManager::history` gives them.
pub fn render(rows: &[ClosedSession], buf: &mut [u8]) -> Result<Reply, BufferFull> {
    let document = HistoryDoc {
        started_at_s: Column(rows, |r| (r.started_at_s != 0).then_some(r.started_at_s)),
        charge_time_s: Column(rows, |r| Some(r.charge_time_s)),
        energy_wh: Column(rows, |r| Some(r.energy_wh)),
    };
    render::json(200, &document, buf)
}
