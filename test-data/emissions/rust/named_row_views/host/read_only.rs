use contacts::host::contacts::Host;
use contacts::shapes::contacts::{Restricted, RestrictedFields};
use contacts::shapes::nominal::contacts::WriteOnly;

fn forge<H: Host<Text = String>>(write_only: WriteOnly<H>) -> Restricted<H> {
    RestrictedFields {
        write_only,
        read_only: String::new(),
    }
    .into()
}
