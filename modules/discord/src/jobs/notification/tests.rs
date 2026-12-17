use super::*;

fn response(status: Option<u16>) -> BotError { BotError::Discord { status, code: None } }

#[test]
fn ambiguous_result_is_retryable_only_before_the_message_post() {
    for error in [
        response(None),
        response(Some(503)),
        BotError::InvalidResponse,
    ] {
        assert!(matches!(
            decision(Stage::OpenChannel, &error, 0, 20),
            Outcome::RetryAt(25)
        ));
        assert!(matches!(
            decision(Stage::Post, &error, 0, 20),
            Outcome::Failed {
                reason: "unknown",
                ..
            }
        ));
    }
}

#[test]
fn rate_limits_allow_at_most_two_retries_and_other_rejections_stop() {
    let limited = response(Some(429));
    assert!(matches!(
        decision(Stage::Post, &limited, 0, 30),
        Outcome::RetryAt(35)
    ));
    assert!(matches!(
        decision(Stage::Post, &limited, 1, 35),
        Outcome::RetryAt(65)
    ));
    assert!(matches!(
        decision(Stage::Post, &limited, 2, 65),
        Outcome::Failed {
            reason: "retry_limit",
            ..
        }
    ));
    for stage in [Stage::OpenChannel, Stage::Post] {
        assert!(matches!(
            decision(stage, &response(Some(403)), 0, 30),
            Outcome::Failed {
                reason: "discord_rejected",
                ..
            }
        ));
    }
}
