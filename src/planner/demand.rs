//! Traffic: users to requests per second and monthly tokens.

use super::Inputs;
use serde::Serialize;

#[derive(Clone, Copy, Debug, Serialize)]
pub struct Demand {
    pub users: f64,
    pub requests_per_day: f64,
    pub average_rps: f64,
    pub peak_rps: f64,
    pub input_tokens_month: f64,
    pub output_tokens_month: f64,
    pub peak_tokens_per_minute: f64,
}

pub fn demand(i: &Inputs, users: f64) -> Demand {
    let requests_per_day = users * i.active_share * i.requests_per_user_day;
    let average_rps = requests_per_day / (i.active_hours * 3600.0);
    let peak_rps = average_rps * i.peak_factor;
    let requests_month = requests_per_day * i.days_per_month;
    Demand {
        users,
        requests_per_day,
        average_rps,
        peak_rps,
        input_tokens_month: requests_month * i.input_tokens,
        output_tokens_month: requests_month * i.output_tokens,
        peak_tokens_per_minute: peak_rps * 60.0 * (i.input_tokens + i.output_tokens),
    }
}
