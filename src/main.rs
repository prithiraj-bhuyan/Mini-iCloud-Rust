mod revision;

use crate::revision::RevisionId;

fn main() {
    println!("Mini iCloud: project setup is ready.");

    let example_revision = RevisionId { replica: 1, seq: 1 };
    println!("Example revision: {:?}", example_revision);
}
