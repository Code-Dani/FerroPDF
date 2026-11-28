//! PDF encryption (AES-256 / AES-128), decryption, and metadata/script sanitization (M6).

use std::collections::BTreeMap;
use std::path::Path;
use std::sync::Arc;

use lopdf::encryption::crypt_filters::{Aes128CryptFilter, Aes256CryptFilter, CryptFilter};
use lopdf::{Document, EncryptionState, EncryptionVersion, Object, Permissions};

use crate::StructError;

/// Supported PDF encryption cipher suites.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum EncryptionAlgorithm {
    /// PDF 2.0 standard AES-256 (V=5, R=6). Recommended default.
    #[default]
    Aes256,
    /// PDF 1.6 compatibility AES-128 (V=4, R=4).
    Aes128,
}

/// Granular user permissions enforced by PDF readers on encrypted documents.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PdfPermissions {
    pub allow_print: bool,
    pub allow_high_quality_print: bool,
    pub allow_copy: bool,
    pub allow_modify: bool,
    pub allow_annotations_and_forms: bool,
}

impl Default for PdfPermissions {
    fn default() -> Self {
        Self {
            allow_print: true,
            allow_high_quality_print: true,
            allow_copy: true,
            allow_modify: false,
            allow_annotations_and_forms: true,
        }
    }
}

impl PdfPermissions {
    fn to_lopdf(self) -> Permissions {
        let mut p = Permissions::COPYABLE_FOR_ACCESSIBILITY;
        if self.allow_print {
            p |= Permissions::PRINTABLE;
        }
        if self.allow_high_quality_print {
            p |= Permissions::PRINTABLE_IN_HIGH_QUALITY;
        }
        if self.allow_copy {
            p |= Permissions::COPYABLE;
        }
        if self.allow_modify {
            p |= Permissions::MODIFIABLE | Permissions::ASSEMBLABLE;
        }
        if self.allow_annotations_and_forms {
            p |= Permissions::ANNOTABLE | Permissions::FILLABLE;
        }
        p
    }
}

/// Configuration for encrypting a PDF document.
#[derive(Debug, Clone)]
pub struct EncryptionOptions {
    pub user_password: String,
    pub owner_password: String,
    pub algorithm: EncryptionAlgorithm,
    pub permissions: PdfPermissions,
    pub encrypt_metadata: bool,
}

impl EncryptionOptions {
    #[must_use]
    pub fn aes256(user_password: String, owner_password: String) -> Self {
        Self {
            user_password,
            owner_password,
            algorithm: EncryptionAlgorithm::Aes256,
            permissions: PdfPermissions::default(),
            encrypt_metadata: true,
        }
    }
}

/// Controls which metadata, scripts, and hidden objects are stripped during sanitization.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SanitizeOptions {
    pub strip_info_dict: bool,
    pub strip_xmp_metadata: bool,
    pub strip_javascript_and_actions: bool,
    pub strip_piece_info: bool,
    pub strip_embedded_files: bool,
}

impl Default for SanitizeOptions {
    fn default() -> Self {
        Self {
            strip_info_dict: true,
            strip_xmp_metadata: true,
            strip_javascript_and_actions: true,
            strip_piece_info: true,
            strip_embedded_files: false,
        }
    }
}

/// Summary of items removed during PDF sanitization.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct SanitizeSummary {
    pub info_removed: bool,
    pub xmp_streams_removed: usize,
    pub scripts_or_actions_removed: usize,
    pub objects_pruned: usize,
}

/// Encrypts `input` with AES-256 (default) or AES-128 and writes the protected PDF to `output`.
///
/// If `input` is already encrypted and `existing_password` is provided, it is decrypted first
/// before re-encrypting with the new credentials.
pub fn encrypt_pdf(
    input: &Path,
    output: &Path,
    options: &EncryptionOptions,
    existing_password: Option<&str>,
) -> Result<(), StructError> {
    if options.user_password.is_empty() && options.owner_password.is_empty() {
        return Err(StructError::InvalidStructure(
            "specifica almeno una password utente o proprietario".to_owned(),
        ));
    }

    let mut doc = Document::load(input)?;
    if doc.is_encrypted() {
        let pw = existing_password.unwrap_or("");
        doc.decrypt(pw)?;
    }

    // Ensure a valid trailer `/ID` array exists (required by AES-128/V4 and standard PDF spec).
    if doc.trailer.get(b"ID").is_err() {
        let mut id_bytes = [0_u8; 16];
        getrandom::fill(&mut id_bytes)
            .map_err(|e| StructError::InvalidStructure(format!("CSPRNG error: {e}")))?;
        let id_obj = Object::String(id_bytes.to_vec(), lopdf::StringFormat::Hexadecimal);
        doc.trailer
            .set("ID", Object::Array(vec![id_obj.clone(), id_obj]));
    }

    let owner_pw = if options.owner_password.is_empty() {
        options.user_password.as_str()
    } else {
        options.owner_password.as_str()
    };
    let user_pw = options.user_password.as_str();
    let permissions = options.permissions.to_lopdf();

    let state = match options.algorithm {
        EncryptionAlgorithm::Aes256 => {
            doc.version = "2.0".to_owned();
            let mut file_key = [0_u8; 32];
            getrandom::fill(&mut file_key)
                .map_err(|e| StructError::InvalidStructure(format!("CSPRNG error: {e}")))?;
            let filter: Arc<dyn CryptFilter> = Arc::new(Aes256CryptFilter);
            let version = EncryptionVersion::V5 {
                encrypt_metadata: options.encrypt_metadata,
                crypt_filters: BTreeMap::from([(b"StdCF".to_vec(), filter)]),
                file_encryption_key: &file_key,
                stream_filter: b"StdCF".to_vec(),
                string_filter: b"StdCF".to_vec(),
                owner_password: owner_pw,
                user_password: user_pw,
                permissions,
            };
            EncryptionState::try_from(version)?
        }
        EncryptionAlgorithm::Aes128 => {
            if doc.version.as_str() < "1.6" {
                doc.version = "1.6".to_owned();
            }
            let filter: Arc<dyn CryptFilter> = Arc::new(Aes128CryptFilter);
            let version = EncryptionVersion::V4 {
                document: &doc,
                encrypt_metadata: options.encrypt_metadata,
                crypt_filters: BTreeMap::from([(b"StdCF".to_vec(), filter)]),
                stream_filter: b"StdCF".to_vec(),
                string_filter: b"StdCF".to_vec(),
                owner_password: owner_pw,
                user_password: user_pw,
                permissions,
            };
            EncryptionState::try_from(version)?
        }
    };

    doc.encrypt(&state)?;
    doc.save(output)?;
    Ok(())
}

/// Decrypts an encrypted PDF using `password` and saves an unencrypted copy to `output`.
pub fn decrypt_pdf(input: &Path, output: &Path, password: &str) -> Result<bool, StructError> {
    let mut doc = Document::load(input)?;
    if !doc.is_encrypted() {
        doc.save(output)?;
        return Ok(false);
    }
    doc.decrypt(password)?;
    doc.save(output)?;
    Ok(true)
}

/// Strips identifying metadata, XMP streams, JavaScript/actions, and unreferenced objects in-place.
pub fn sanitize_document(doc: &mut Document, options: &SanitizeOptions) -> SanitizeSummary {
    let mut summary = SanitizeSummary::default();

    if options.strip_info_dict && doc.trailer.remove(b"Info").is_some() {
        summary.info_removed = true;
    }

    let obj_ids: Vec<_> = doc.objects.keys().copied().collect();
    for id in obj_ids {
        let Some(obj) = doc.objects.get_mut(&id) else {
            continue;
        };
        let dict = match obj {
            Object::Dictionary(d) => d,
            Object::Stream(s) => &mut s.dict,
            _ => continue,
        };

        if options.strip_xmp_metadata && dict.remove(b"Metadata").is_some() {
            summary.xmp_streams_removed += 1;
        }
        if options.strip_piece_info {
            dict.remove(b"PieceInfo");
        }
        if options.strip_javascript_and_actions {
            for key in [b"JavaScript".as_slice(), b"JS", b"OpenAction", b"AA"] {
                if dict.remove(key).is_some() {
                    summary.scripts_or_actions_removed += 1;
                }
            }
            if let Ok(Object::Dictionary(names)) = dict.get_mut(b"Names")
                && names.remove(b"JavaScript").is_some()
            {
                summary.scripts_or_actions_removed += 1;
            }
        }
        if options.strip_embedded_files
            && let Ok(Object::Dictionary(names)) = dict.get_mut(b"Names")
        {
            names.remove(b"EmbeddedFiles");
        }
    }

    let pruned = doc.prune_objects();
    summary.objects_pruned = pruned.len();
    summary
}

/// Loads `input`, strips metadata/XMP/scripts/orphaned objects, and writes the sanitized PDF to `output`.
pub fn sanitize_pdf(
    input: &Path,
    output: &Path,
    options: &SanitizeOptions,
    password: Option<&str>,
) -> Result<SanitizeSummary, StructError> {
    let mut doc = Document::load(input)?;
    if doc.is_encrypted() {
        doc.decrypt(password.unwrap_or(""))?;
    }
    let summary = sanitize_document(&mut doc, options);
    doc.compress();
    doc.save(output)?;
    Ok(summary)
}
