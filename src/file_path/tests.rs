use super::validate;

#[test]
fn relative_names_allow_folders_spaces_hidden_files_and_unicode() {
    for path in [
        "notes.txt",
        "photos/trip.jpg",
        "My Notes/draft.txt",
        ".env",
        "café.txt",
    ] {
        assert!(validate(path).is_ok(), "valid path rejected: {:?}", path);
    }
}

#[test]
fn invalid_names_are_rejected_instead_of_normalized() {
    let invalid = [
        ".mini-icloud/owner",
        ".MINI-ICLOUD/notes.txt",
        "",
        "/notes.txt",
        "notes.txt/",
        "../notes.txt",
        "a/../notes.txt",
        "./notes.txt",
        "a/./notes.txt",
        "a//notes.txt",
        r"a\notes.txt",
        "C:/notes.txt",
        "notes:backup.txt",
        "notes\0.txt",
        "notes\n.txt",
        "notes\t.txt",
    ];
    for path in invalid {
        assert!(validate(path).is_err(), "invalid path accepted: {:?}", path);
    }
}
