use contacts::host::contacts::Host;
use contacts::shapes::contacts::{Restricted, RestrictedFields};
use contacts::shapes::nominal::contacts::ReadOnly;

fn reveal<H: Host<Text = String>>(value: Restricted<H>) -> String {
    let fields: RestrictedFields<String, ReadOnly<H>> = value.into();
    fields.write_only
}
