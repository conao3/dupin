use std::cell::RefCell;

use rquickjs::{Ctx, Function, Module, WriteOptions};
use serde::{Deserialize, Serialize};

pub const MAX_TIME: i64 = 8_640_000_000_000_000;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Environment {
    pub now: i64,
    pub seed: u32,
}

impl Environment {
    pub fn is_valid(&self) -> bool {
        (-MAX_TIME..=MAX_TIME).contains(&self.now)
    }
}

const PRELUDE: &str = r#"export default function (fixed, seed) {
	'use strict';
	const RealDate = Date;
	const construct = Reflect.construct;
	function FixedDate(...args) {
		if (new.target === undefined) return new RealDate(fixed).toString();
		return construct(RealDate, args.length === 0 ? [fixed] : args, new.target);
	}
	const method = (value) => ({ value, writable: true, configurable: true });
	Object.defineProperties(FixedDate, {
		prototype: { value: RealDate.prototype },
		now: method(function now() {
			return fixed;
		}),
		parse: method(RealDate.parse),
		UTC: method(RealDate.UTC),
		length: { value: RealDate.length },
		name: { value: 'Date' },
	});
	Object.defineProperty(RealDate.prototype, 'constructor', method(FixedDate));
	Object.defineProperty(globalThis, 'Date', method(FixedDate));
	let state = seed >>> 0;
	Object.defineProperty(
		Math,
		'random',
		method(function random() {
			state = (state + 0x6d2b79f5) >>> 0;
			let t = state;
			t = Math.imul(t ^ (t >>> 15), t | 1);
			t ^= t + Math.imul(t ^ (t >>> 7), t | 61);
			return ((t ^ (t >>> 14)) >>> 0) / 4294967296;
		}),
	);
}"#;

const PRELUDE_MODULE: &str = "dupin:environment";

thread_local! {
    static PRELUDE_BYTECODE: RefCell<Option<Vec<u8>>> = const { RefCell::new(None) };
}

pub(crate) fn install(ctx: &Ctx<'_>, environment: &Environment) -> rquickjs::Result<()> {
    let compiled = PRELUDE_BYTECODE.with_borrow(Clone::clone);
    let module = match compiled {
        // SAFETY: this thread wrote the bytes from the prelude it had just parsed.
        Some(bytecode) => unsafe { Module::load(ctx.clone(), &bytecode)? },
        None => {
            let module = Module::declare(ctx.clone(), PRELUDE_MODULE, PRELUDE)?;
            let bytecode = module.write(WriteOptions::default())?;
            PRELUDE_BYTECODE.with_borrow_mut(|kept| *kept = Some(bytecode));
            module
        }
    };
    let (module, evaluated) = module.eval()?;
    evaluated.finish::<()>()?;
    let prelude: Function = module.get("default")?;
    prelude.call((environment.now as f64, environment.seed))
}
