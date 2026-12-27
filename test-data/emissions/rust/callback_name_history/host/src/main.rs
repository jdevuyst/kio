#![allow(deprecated)]
use callback::ffi::env::contacts::{preserved, preserved_};
use callback::ffi::exp::contacts::{keep, refill, refill_, relay, relay_};
use callback::shapes::KioUnit;

fn main() {
    let _: Option<keep::FirstFn<KioUnit>> = None;
    let _: Option<keep::Pair> = None;
    let _: Option<preserved::ValueFn<KioUnit>> = None;
    let _: Option<preserved_::another::Value> = None;
    let _: Option<relay::ValueFn<KioUnit>> = None;
    let _: Option<relay::ValueFn_> = None;
    let _: Option<relay_::another::Value> = None;
    let _: Option<refill::ValueFn> = None;
    let _: Option<refill::ValueFn_<KioUnit>> = None;
    let _: Option<refill_::another::Value> = None;
}
