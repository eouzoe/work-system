use serde::Deserialize;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize, schemars::JsonSchema)]
pub enum Clarity {
    #[serde(rename = "autonomous")]
    Autonomous,
    #[serde(rename = "clear")]
    Clear,
    #[serde(rename = "explicit-open")]
    ExplicitOpen,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize, schemars::JsonSchema)]
pub enum EffectClass {
    A,
    B,
    C,
}

#[derive(Clone, Copy, Debug, Deserialize, schemars::JsonSchema)]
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
    if input.effect_class == EffectClass::C
        || !input.reversible
        || input.clarity == Clarity::ExplicitOpen
    {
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

#[cfg(kani)]
impl kani::Arbitrary for Clarity {
    fn any() -> Self {
        match kani::any::<u8>() % 3 {
            0 => Clarity::Autonomous,
            1 => Clarity::Clear,
            _ => Clarity::ExplicitOpen,
        }
    }
}

#[cfg(kani)]
impl kani::Arbitrary for EffectClass {
    fn any() -> Self {
        match kani::any::<u8>() % 3 {
            0 => EffectClass::A,
            1 => EffectClass::B,
            _ => EffectClass::C,
        }
    }
}

#[cfg(kani)]
mod proofs {
    use super::*;

    fn any_input() -> AnomalyInput {
        AnomalyInput {
            clarity: kani::any(),
            compensation_known: kani::any(),
            credential_ok: kani::any(),
            effect_class: kani::any(),
            legal: kani::any(),
            occurred: kani::any(),
            reversible: kani::any(),
        }
    }

    #[kani::proof]
    fn route_is_total() {
        let input = any_input();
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
    fn route_holdask_strict_branch() {
        let input = any_input();
        if input.legal
            && input.credential_ok
            && (input.effect_class == EffectClass::C
                || !input.reversible
                || input.clarity == Clarity::ExplicitOpen)
        {
            assert_eq!(route_anomaly(&input), Route::HoldAsk);
        }
    }

    #[kani::proof]
    fn route_holdask_compensation_branch() {
        let input = any_input();
        if input.legal
            && input.credential_ok
            && input.effect_class != EffectClass::C
            && input.reversible
            && input.clarity != Clarity::ExplicitOpen
            && !input.compensation_known
        {
            assert_eq!(route_anomaly(&input), Route::HoldAsk);
        }
    }

    #[kani::proof]
    fn route_undo_branch() {
        let input = any_input();
        if input.legal
            && input.credential_ok
            && input.effect_class != EffectClass::C
            && input.reversible
            && input.clarity != Clarity::ExplicitOpen
            && input.compensation_known
            && input.occurred
        {
            assert_eq!(route_anomaly(&input), Route::Undo);
        }
    }

    #[kani::proof]
    fn route_proceed_assumed_branch() {
        let input = any_input();
        if input.legal
            && input.credential_ok
            && input.effect_class != EffectClass::C
            && input.reversible
            && input.clarity != Clarity::ExplicitOpen
            && input.compensation_known
            && !input.occurred
            && input.clarity == Clarity::Autonomous
        {
            assert_eq!(route_anomaly(&input), Route::ProceedAssumed);
        }
    }

    #[kani::proof]
    fn route_proceed_branch() {
        let input = any_input();
        if input.legal
            && input.credential_ok
            && input.effect_class != EffectClass::C
            && input.reversible
            && input.clarity != Clarity::ExplicitOpen
            && input.compensation_known
            && !input.occurred
            && input.clarity == Clarity::Clear
        {
            assert_eq!(route_anomaly(&input), Route::Proceed);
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
    }
}
