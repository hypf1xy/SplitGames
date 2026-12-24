use std::collections::HashSet;

#[derive(Debug, thiserror::Error, PartialEq, Eq)]
pub enum ValidationError {
    #[error("Geçersiz slug: {0:?}")]
    InvalidSlug(String),
    #[error("En az bir profil adı gereklidir")]
    EmptyProfiles,
    #[error("Geçersiz profil adı: {0:?}")]
    InvalidProfile(String),
    #[error("Tekrarlanan profil adı: {0:?}")]
    DuplicateProfile(String),
}

pub fn valid_slug(slug: &str) -> bool {
    if slug.is_empty() || slug.len() > 128 {
        return false;
    }
    if slug.starts_with('.') || slug.starts_with('-') || slug.contains("..") {
        return false;
    }
    slug.bytes()
        .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'_' | b'-'))
}

pub fn validate_profiles(profiles: &[String]) -> Result<Vec<String>, ValidationError> {
    let mut cleaned = Vec::with_capacity(profiles.len());
    let mut seen = HashSet::with_capacity(profiles.len());
    for raw in profiles {
        if raw.is_empty() {
            continue;
        }
        if raw == "."
            || raw == ".."
            || raw.starts_with('-')
            || raw.contains(['/', '\\', '\0'])
            || raw.chars().any(|c| c.is_whitespace() || c.is_control())
        {
            return Err(ValidationError::InvalidProfile(raw.clone()));
        }
        if !seen.insert(raw.clone()) {
            return Err(ValidationError::DuplicateProfile(raw.clone()));
        }
        cleaned.push(raw.clone());
    }
    if cleaned.is_empty() {
        return Err(ValidationError::EmptyProfiles);
    }
    Ok(cleaned)
}

pub fn valid_hex_color(color: &str) -> bool {
    let bytes = color.as_bytes();
    bytes.len() == 7 && bytes[0] == b'#' && bytes[1..].iter().all(u8::is_ascii_hexdigit)
}

pub fn valid_evdev_path(path: &str) -> bool {
    let Some(suffix) = path.strip_prefix("/dev/input/event") else {
        return false;
    };
    !suffix.is_empty() && suffix.bytes().all(|b| b.is_ascii_digit())
}

pub fn valid_steamid64(id: &str) -> bool {
    id.len() == 17 && id.starts_with("7656119") && id.bytes().all(|b| b.is_ascii_digit())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn slug_rules() {
        assert!(valid_slug("dead-island-2"));
        assert!(valid_slug("cod_bo2.mp"));
        assert!(!valid_slug(""));
        assert!(!valid_slug(".hidden"));
        assert!(!valid_slug("-bad"));
        assert!(!valid_slug("a..b"));
        assert!(!valid_slug("a/b"));
        assert!(!valid_slug("a\\b"));
        assert!(!valid_slug("has space"));
    }

    #[test]
    fn profile_rules() {
        assert_eq!(
            validate_profiles(&["Player1".into(), "Player2".into()]).expect("ok"),
            vec!["Player1", "Player2"]
        );
        assert_eq!(validate_profiles(&[]), Err(ValidationError::EmptyProfiles));
        assert!(validate_profiles(&[".".into()]).is_err());
        assert!(validate_profiles(&["..".into()]).is_err());
        assert!(validate_profiles(&["a/b".into()]).is_err());
        assert!(validate_profiles(&["a\\b".into()]).is_err());
        assert!(validate_profiles(&["Player 1".into()]).is_err());
        assert_eq!(
            validate_profiles(&["P1".into(), "P1".into()]),
            Err(ValidationError::DuplicateProfile("P1".into()))
        );
    }

    #[test]
    fn misc_validators() {
        assert!(valid_hex_color("#4f8cff"));
        assert!(!valid_hex_color("4f8cff"));
        assert!(!valid_hex_color("#fff"));
        assert!(!valid_hex_color("#4f8cfg"));

        assert!(valid_evdev_path("/dev/input/event0"));
        assert!(!valid_evdev_path("/dev/input/event/../js0"));
        assert!(!valid_evdev_path("/dev/input/js0"));

        assert!(valid_steamid64("76561198000000001"));
        assert!(!valid_steamid64("7656119800000001"));
        assert!(!valid_steamid64("76561188000000001"));
    }
}

#[cfg(test)]
mod validate_profile_flag_tests {
    use super::*;

    #[test]
    fn rejects_leading_dash_profile_name() {
        assert!(validate_profiles(&["-evil".into()]).is_err());
        assert!(validate_profiles(&["Player1".into()]).is_ok());
    }
}
