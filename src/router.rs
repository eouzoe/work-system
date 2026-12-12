use serde::Deserialize;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize)]
pub enum Clarity {
    #[serde(rename = "autonomous")]
    Autonomous,
    #[serde(rename = "clear")]
    Clear,
    #[serde(rename = "explicit-open")]
    ExplicitOpen,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize)]
pub enum EffectClass {
    A,
    B,
    C,
}

#[derive(Clone, Copy, Debug, Deserialize)]
pub struct AnomalyInput {
    pub clarity: Clarity,
    #[serde(rename = "comp")]
    pub compensation_known: bool,
    #[serde(rename = "cred")]
    pub credential_ok: bool,
    #[serde(rename = "cls")]
    pub effect_class: EffectClass,
    pub legal: bool,
    #[serde(rename = "occ")]
    pub occurred: bool,
    #[serde(rename = "rev")]
    pub reversible: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Route {
    HoldAsk,
    Proceed,
    ProceedAssumed,
    Reject,
    Undo,
}

impl Route {
    pub fn as_str(&self) -> &'static str {
        match self {
            Route::HoldAsk => "hold-ask",
            Route::Proceed => "proceed",
            Route::ProceedAssumed => "proceed-assumed",
            Route::Reject => "reject",
            Route::Undo => "undo",
        }
    }
}

pub fn route_anomaly(input: &AnomalyInput) -> Route {
    if !input.legal || !input.credential_ok {
        return Route::Reject;
    }
    if input.effect_class == EffectClass::C || !input.reversible || input.clarity == Clarity::ExplicitOpen {
        return Route::HoldAsk;
    }
    if !input.compensation_known {
        return Route::HoldAsk;
    }
    if input.occurred {
        return Route::Undo;
    }
    if input.clarity == Clarity::Autonomous {
        return Route::ProceedAssumed;
    }
    Route::Proceed
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum GateState {
    Blocked,
    Defer,
    Ready,
}

impl GateState {
    pub fn as_str(&self) -> &'static str {
        match self {
            GateState::Blocked => "blocked",
            GateState::Defer => "defer",
            GateState::Ready => "ready",
        }
    }
}

pub fn gate_state(has_issues: bool, open_explicit: u32) -> GateState {
    if has_issues {
        GateState::Blocked
    } else if open_explicit > 0 {
        GateState::Defer
    } else {
        GateState::Ready
    }
}

#[cfg(kani)]
mod proofs {
    use super::*;

    #[kani::proof]
    fn route_is_total() {
        let clarity = kani::any::<Clarity>();
        let input = AnomalyInput {
            clarity,
            compensation_known: kani::any(),
            credential_ok: kani::any(),
            effect_class: kani::any(),
            legal: kani::any(),
            occurred: kani::any(),
            reversible: kani::any(),
        };
        let route = route_anomaly(&input);
        assert!(matches!(
            route,
            Route::HoldAsk | Route::Proceed | Route::ProceedAssumed | Route::Reject | Route::Undo
        ));
        if !input.legal || !input.credential_ok {
            assert_eq!(route, Route::Reject);
        }
    }

    #[kani::proof]
    fn gate_is_total_and_ordered() {
        let has_issues: bool = kani::any();
        let open_explicit: u32 = kani::any();
        let state = gate_state(has_issues, open_explicit);
        if has_issues {
            assert_eq!(state, GateState::Blocked);
        } else if open_explicit > 0 {
            assert_eq!(state, GateState::Defer);
        } else {
            assert_eq!(state, GateState::Ready);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn inp() -> AnomalyInput {
        AnomalyInput {
            clarity: Clarity::Clear,
            compensation_known: true,
            credential_ok: true,
            effect_class: EffectClass::B,
            legal: true,
            occurred: false,
            reversible: true,
        }
    }

    #[test]
    fn router_matches_spec_precedence() {
        let mut i = inp();
        i.legal = false;
        assert_eq!(route_anomaly(&i), Route::Reject);
        let mut i = inp();
        i.effect_class = EffectClass::C;
        assert_eq!(route_anomaly(&i), Route::HoldAsk);
        let mut i = inp();
        i.occurred = true;
        assert_eq!(route_anomaly(&i), Route::Undo);
        let mut i = inp();
        i.clarity = Clarity::Autonomous;
        assert_eq!(route_anomaly(&i), Route::ProceedAssumed);
        assert_eq!(route_anomaly(&inp()), Route::Proceed);
        assert_eq!(gate_state(true, 0), GateState::Blocked);
        assert_eq!(gate_state(false, 2), GateState::Defer);
        assert_eq!(gate_state(false, 0), GateState::Ready);
    }
}
