use soroban_sdk::contractevent;

#[contractevent]
pub struct OpeningsPaused {
    pub paused: bool,
}
