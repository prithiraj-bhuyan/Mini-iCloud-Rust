use std::fs;
use std::io;
use std::io::Write;
use std::path::PathBuf;

use sha2::{Digest, Sha256};
use tempfile::NamedTempFile;

/// Holds the directory where immutable file contents will be stored.
#[derive(Debug)]
pub struct BlobStore {
    root: PathBuf,
}

impl BlobStore {
    /// Create the directory if needed, or open an existing one without clearing it.
    pub fn new(root: PathBuf) -> io::Result<Self> {
        fs::create_dir_all(&root)?;
        Ok(Self { root })
    }

    /// Derive an ID from the bytes alone, without reading or writing storage.
    pub fn id_for(contents: &[u8]) -> String {
        let mut hasher = Sha256::new();
        hasher.update(contents);
        let digest = hasher.finalize();
        format!("{:x}", digest)
    }

    /// Store complete bytes under their content ID without replacing an existing blob.
    /// This first implementation targets local macOS/Linux filesystems with hard links.
    pub fn put(&self, contents: &[u8]) -> io::Result<String> {
        let blob_id = Self::id_for(contents);
        let destination = self.root.join(&blob_id);

        // Stage the complete content on the same filesystem as the destination.
        let mut temporary = NamedTempFile::new_in(&self.root)?;
        temporary.write_all(contents)?;
        temporary.as_file().sync_all()?;

        // Add the final name only after the content is complete. Never overwrite it.
        match fs::hard_link(temporary.path(), &destination) {
            Ok(()) => {}
            Err(error) => {
                if error.kind() == io::ErrorKind::AlreadyExists {
                    let existing_contents = fs::read(&destination)?;
                    if existing_contents.as_slice() != contents {
                        return Err(io::Error::new(
                            io::ErrorKind::InvalidData,
                            "blob ID exists with different contents",
                        ));
                    }
                } else {
                    return Err(error);
                }
            }
        }

        temporary.close()?;
        let directory = fs::File::open(&self.root)?;
        directory.sync_all()?;
        Ok(blob_id)
    }

    /// Read a blob only if its name is a valid ID and its bytes match that ID.
    pub fn get(&self, blob_id: &str) -> io::Result<Vec<u8>> {
        if blob_id.len() != 64 {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "invalid blob ID",
            ));
        }
        for byte in blob_id.bytes() {
            let is_digit = byte.is_ascii_digit();
            let is_hex_letter = (b'a'..=b'f').contains(&byte);
            if !is_digit && !is_hex_letter {
                return Err(io::Error::new(
                    io::ErrorKind::InvalidInput,
                    "invalid blob ID",
                ));
            }
        }

        let path = self.root.join(blob_id);
        let contents = fs::read(path)?;
        if Self::id_for(&contents) != blob_id {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "stored blob contents do not match its ID",
            ));
        }

        Ok(contents)
    }

    #[cfg(test)]
    pub fn root(&self) -> &std::path::Path {
        &self.root
    }
}

#[cfg(test)]
mod tests;
