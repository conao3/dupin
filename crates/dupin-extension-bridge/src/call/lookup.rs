use dupin_broker::Request;
use serde::Deserialize;
use serde_json::{Value, json};

use super::Op;
use crate::Session;
use crate::services::Failure;

const MAX_WORD_CHARS: usize = 200;
const MAX_EXPRESSION_BYTES: usize = 512;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Word {
    word: String,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Expression {
    expression: String,
}

impl Session {
    pub(super) fn dictionary(&self, op: &Op<'_>) -> Result<Value, Failure> {
        if op.method != "lookup" {
            return Err(op.unknown());
        }
        let Word { word } = op.decode()?;
        let word = word.trim();
        if word.is_empty() || word.chars().count() > MAX_WORD_CHARS || word.chars().any(char::is_control) {
            return Err(Failure::invalid(format!(
                "a word is 1–{MAX_WORD_CHARS} characters without control characters"
            )));
        }
        let permit = self.permit(&Request::DictionaryLookup, op.asker)?;
        let entries = self.bridge.services.dictionary.lookup(word)?;
        self.release(&permit, op.asker)?;
        Ok(json!({ "entries": entries }))
    }

    pub(super) fn calculator(&self, op: &Op<'_>) -> Result<Value, Failure> {
        if op.method != "evaluate" {
            return Err(op.unknown());
        }
        let Expression { expression } = op.decode()?;
        if expression.trim().is_empty()
            || expression.len() > MAX_EXPRESSION_BYTES
            || expression.chars().any(char::is_control)
        {
            return Err(Failure::invalid(format!(
                "an expression is 1–{MAX_EXPRESSION_BYTES} bytes on one line"
            )));
        }
        let permit = self.permit(&Request::CalculatorEvaluate, op.asker)?;
        let answer = self
            .bridge
            .services
            .calculator
            .evaluate(&expression, op.asker.ended)?;
        self.release(&permit, op.asker)?;
        Ok(answer)
    }
}
