//! Anthropic's standard first-party prices, which the cache alarm and the
//! session cost need. Fast mode and partner platforms cost more.

/// Dollars per million tokens of one model.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Rates {
    /// Base input. A cache write costs this times the write multiplier.
    pub input: f64,
    pub output: f64,
    pub cache_read: f64,
}

/// The rates for a prompt of `prompt_tokens`. `None` for a model not in the table.
pub fn rates(model: &str, prompt_tokens: u64) -> Option<Rates> {
    // Longer ids first, so "claude-opus-5-5" does not match "claude-opus-5".
    // [id, input, cache read]; `None` reads the cache at a tenth of the input.
    const PRICES: [(&str, f64, Option<f64>); 14] = [
        ("claude-fable-5-2", 8.0, Some(0.20)),
        ("claude-mythos-5-2", 8.0, Some(0.20)),
        ("claude-fable-5-1", 10.0, None),
        ("claude-mythos-5-1", 10.0, None),
        ("claude-fable-5", 10.0, None),
        ("claude-opus-5-5", 4.0, Some(0.20)),
        ("claude-opus-5", 5.0, None),
        ("claude-opus-4-8", 5.0, None),
        ("claude-opus-4-7", 5.0, None),
        ("claude-opus-4-6", 5.0, None),
        ("claude-sonnet-5-5", 2.0, Some(0.10)),
        ("claude-sonnet-5", 2.0, None),
        ("claude-sonnet-4-6", 3.0, None),
        ("claude-haiku-4-5", 1.0, None),
    ];
    // Every model's output costs five times its input.
    let card = |input: f64, cache_read: Option<f64>| Rates { input, output: input * 5.0, cache_read: cache_read.unwrap_or(input / 10.0) };
    if model.starts_with("claude-haiku-5-5") {
        // Haiku 5.5 has a second rate card for prompts over 100k tokens.
        return Some(card(if prompt_tokens > 100_000 { 0.5 } else { 0.1 }, None));
    }
    PRICES.iter().find(|(id, ..)| model.starts_with(id)).map(|&(_, input, cache_read)| card(input, cache_read))
}

/// Base input price in dollars per million tokens for a prompt of
/// `prompt_tokens`. `None` for a model not in the table.
pub fn input_usd_per_mtok(model: &str, prompt_tokens: u64) -> Option<f64> {
    rates(model, prompt_tokens).map(|r| r.input)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn matches_the_longest_id_and_the_haiku_rate_cards() {
        assert_eq!(input_usd_per_mtok("claude-opus-5-5", 1), Some(4.0));
        assert_eq!(input_usd_per_mtok("claude-opus-5", 1), Some(5.0));
        assert_eq!(input_usd_per_mtok("claude-haiku-4-5-20251001", 1), Some(1.0));
        assert_eq!(input_usd_per_mtok("claude-haiku-5-5", 100_000), Some(0.1));
        assert_eq!(input_usd_per_mtok("claude-haiku-5-5", 100_001), Some(0.5));
        assert_eq!(input_usd_per_mtok("gpt-9", 1), None);
    }

    #[test]
    fn output_and_cache_read_rates() {
        assert_eq!(rates("claude-opus-5-5", 1), Some(Rates { input: 4.0, output: 20.0, cache_read: 0.2 }));
        assert_eq!(rates("claude-opus-4-8", 1), Some(Rates { input: 5.0, output: 25.0, cache_read: 0.5 }));
    }
}
