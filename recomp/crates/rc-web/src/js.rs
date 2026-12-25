// SPDX-License-Identifier: MIT
//! The browser's objects, by the names their members have.

use js_sys::{Array, Function, Object, Promise, Reflect};
use wasm_bindgen::JsCast;
use wasm_bindgen::prelude::*;
use wasm_bindgen_futures::JsFuture;

pub type Result<T = JsValue> = std::result::Result<T, JsValue>;

pub fn global(name: &str) -> JsValue {
    get(&js_sys::global(), name)
}

pub fn get(o: &JsValue, key: &str) -> JsValue {
    Reflect::get(o, &key.into()).unwrap_or(JsValue::UNDEFINED)
}

pub fn set(o: &JsValue, key: &str, value: impl Into<JsValue>) {
    let _ = Reflect::set(o, &key.into(), &value.into());
}

/// An object with these members.
pub fn object(members: &[(&str, JsValue)]) -> JsValue {
    let o: JsValue = Object::new().into();
    for (k, v) in members {
        set(&o, k, v.clone());
    }
    o
}

fn function(o: &JsValue, method: &str) -> Result<Function> {
    get(o, method)
        .dyn_into()
        .map_err(|_| JsValue::from_str(&format!("the browser has no {method}()")))
}

pub fn call(o: &JsValue, method: &str, args: &[JsValue]) -> Result {
    function(o, method)?.apply(o, &args.iter().cloned().collect::<Array>())
}

pub fn new(class: &str, args: &[JsValue]) -> Result {
    let class = function(&js_sys::global(), class)?;
    Reflect::construct(&class, &args.iter().cloned().collect::<Array>())
}

/// What a promise gives (or the value itself).
pub async fn wait(value: JsValue) -> Result {
    JsFuture::from(Promise::resolve(&value)).await
}

/// `await o.method(args)`.
pub async fn ask(o: &JsValue, method: &str, args: &[JsValue]) -> Result {
    wait(call(o, method, args)?).await
}

/// A message for people from what was thrown.
pub fn message(e: &JsValue) -> String {
    e.as_string()
        .or_else(|| get(e, "message").as_string())
        .unwrap_or_else(|| format!("{e:?}"))
}

/// A function the browser may keep and call as long as the page lives.
pub fn callback(f: impl FnMut(JsValue) + 'static) -> JsValue {
    Closure::<dyn FnMut(JsValue)>::new(f).into_js_value()
}

/// `target.addEventListener(event, f)`.
pub fn listen(target: &JsValue, event: &str, f: impl FnMut(JsValue) + 'static) {
    let _ = call(target, "addEventListener", &[event.into(), callback(f)]);
}
