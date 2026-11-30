/// Accept slash-separated relative names without changing their spelling.
pub fn validate(path: &str) -> Result<(), String> {
    if path.is_empty() {
        return Err(String::from("file path must not be empty"));
    }

    for component in path.split('/') {
        if component.is_empty() || component == "." || component == ".." {
            return Err(String::from(
                "file path must contain only named relative components",
            ));
        }
    }
    for character in path.chars() {
        if character == '\\' || character == ':' || character.is_control() {
            return Err(String::from("file path contains an unsupported character"));
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests;
