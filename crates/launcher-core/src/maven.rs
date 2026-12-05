//! Maven coordinate helpers: `group:artifact:version[:classifier][@ext]`.

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Coord {
    pub group: String,
    pub artifact: String,
    pub version: String,
    pub classifier: Option<String>,
    pub ext: String,
}

impl Coord {
    pub fn parse(s: &str) -> Option<Self> {
        let (main, ext) = match s.split_once('@') {
            Some((m, e)) => (m, e.to_string()),
            None => (s, "jar".to_string()),
        };
        let mut parts = main.split(':');
        let group = parts.next()?.to_string();
        let artifact = parts.next()?.to_string();
        let version = parts.next()?.to_string();
        let classifier = parts.next().map(str::to_string);
        Some(Coord { group, artifact, version, classifier, ext })
    }

    /// Relative path inside a Maven repository / the libraries folder.
    pub fn path(&self) -> String {
        let file = match &self.classifier {
            Some(c) => format!("{}-{}-{}.{}", self.artifact, self.version, c, self.ext),
            None => format!("{}-{}.{}", self.artifact, self.version, self.ext),
        };
        format!("{}/{}/{}/{}", self.group.replace('.', "/"), self.artifact, self.version, file)
    }

    /// Identity without version, used to de-duplicate libraries when merging
    /// a loader profile over vanilla (the loader's copy wins).
    pub fn key(&self) -> String {
        format!("{}:{}:{}", self.group, self.artifact, self.classifier.as_deref().unwrap_or(""))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn paths() {
        let c = Coord::parse("org.lwjgl:lwjgl:3.3.3:natives-macos-arm64").unwrap();
        assert_eq!(c.path(), "org/lwjgl/lwjgl/3.3.3/lwjgl-3.3.3-natives-macos-arm64.jar");
        let c = Coord::parse("net.minecraftforge:forge:1.20.1-47.2.0:client@zip").unwrap();
        assert_eq!(c.path(), "net/minecraftforge/forge/1.20.1-47.2.0/forge-1.20.1-47.2.0-client.zip");
    }
}
