use crate::ConfigError;

const FILE: &str = "music";
const MAX_CLASSES: usize = 32;
const MAX_CLASS_NAME: usize = 79;
const MAX_DIRECTORY: usize = 255;

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct MusicOnHold {
    classes: Vec<MusicFilesClass>,
}

impl MusicOnHold {
    pub fn from_directories(entries: &[(&str, &str)]) -> Result<Self, ConfigError> {
        let mut catalog = Self::default();
        for (index, &(name, directory)) in entries.iter().enumerate() {
            let line = index + 1;
            if catalog.class(name).is_some() {
                return Err(ConfigError::at(FILE, line, "duplicate music class"));
            }
            if index >= MAX_CLASSES {
                return Err(ConfigError::at(FILE, line, "music classes exceed 32"));
            }
            catalog.classes.push(MusicFilesClass {
                name: MusicClassName::parse(name.into(), line)?,
                directory: MusicDirectory::parse(directory, line)?,
                directory_line: line,
            });
        }
        Ok(catalog)
    }

    pub fn classes(&self) -> &[MusicFilesClass] {
        &self.classes
    }

    pub fn class(&self, name: &str) -> Option<&MusicFilesClass> {
        self.classes
            .iter()
            .find(|class| class.name.as_str().eq_ignore_ascii_case(name))
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MusicClassName(String);

impl MusicClassName {
    pub fn as_str(&self) -> &str {
        &self.0
    }

    fn parse(value: String, line: usize) -> Result<Self, ConfigError> {
        if value.is_empty() || value.len() > MAX_CLASS_NAME {
            return Err(ConfigError::at(
                FILE,
                line,
                "music class name must contain 1 to 79 bytes",
            ));
        }
        Ok(Self(value))
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MusicDirectory(String);

impl MusicDirectory {
    pub fn as_str(&self) -> &str {
        &self.0
    }

    fn parse(value: &str, line: usize) -> Result<Self, ConfigError> {
        if value.is_empty()
            || value.len() > MAX_DIRECTORY
            || value.chars().any(char::is_control)
            || !value.split('/').all(portable_component)
        {
            return Err(ConfigError::at(
                FILE,
                line,
                "directory requires 1 to 255 bytes of portable relative components",
            ));
        }
        Ok(Self(value.into()))
    }
}

fn portable_component(component: &str) -> bool {
    !component.is_empty()
        && !component.ends_with([' ', '.'])
        && !component.contains(['<', '>', ':', '"', '\\', '|', '?', '*'])
        && !reserved_device(component)
}

fn reserved_device(component: &str) -> bool {
    let basename = component
        .split_once('.')
        .map_or(component, |(basename, _)| basename);
    if ["CON", "PRN", "AUX", "NUL"]
        .iter()
        .any(|device| basename.eq_ignore_ascii_case(device))
    {
        return true;
    }
    let Some(prefix) = basename.get(..3) else {
        return false;
    };
    ["COM", "LPT"]
        .iter()
        .any(|device| prefix.eq_ignore_ascii_case(device))
        && matches!(
            basename.get(3..),
            Some("1" | "2" | "3" | "4" | "5" | "6" | "7" | "8" | "9" | "¹" | "²" | "³")
        )
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MusicFilesClass {
    name: MusicClassName,
    directory: MusicDirectory,
    directory_line: usize,
}

impl MusicFilesClass {
    pub fn name(&self) -> &MusicClassName {
        &self.name
    }

    pub fn directory(&self) -> &MusicDirectory {
        &self.directory
    }

    pub fn directory_line(&self) -> usize {
        self.directory_line
    }
}
