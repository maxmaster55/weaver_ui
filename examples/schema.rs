//! Print the catalog for a model: `cargo run --example schema` writes the
//! prompt guide, and `cargo run --example schema -- --json` the JSON Schema.

use weaver_genui::Catalog;

fn main() {
    let catalog = Catalog::desktop();
    if std::env::args().any(|arg| arg == "--json") {
        println!("{}", catalog.json_schema());
    } else {
        print!("{}", catalog.prompt());
    }
}
