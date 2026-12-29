//! The tools and their libraries: not shipped with the plugin, but taken from the machine's
//! Maven repository or downloaded from Maven Central the first time a tool is used, each file
//! checked against the SHA-256 written here.

use std::path::{Path, PathBuf};

/// Where Maven Central keeps jars.
const CENTRAL: &str = "https://repo.maven.apache.org/maven2";

/// A jar on Maven Central.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Library {
    pub group: &'static str,
    pub artifact: &'static str,
    pub version: &'static str,
    /// Empty for the artifact's own jar.
    pub classifier: &'static str,
    pub sha256: &'static str,
    pub size: u64,
}

const fn library(
    group: &'static str,
    artifact: &'static str,
    version: &'static str,
    classifier: &'static str,
    sha256: &'static str,
    size: u64,
) -> Library {
    Library {
        group,
        artifact,
        version,
        classifier,
        sha256,
        size,
    }
}

impl Library {
    pub fn file_name(&self) -> String {
        let Self {
            artifact, version, ..
        } = self;
        match self.classifier {
            "" => format!("{artifact}-{version}.jar"),
            classifier => format!("{artifact}-{version}-{classifier}.jar"),
        }
    }

    /// Its path in a Maven repository.
    pub fn repository_path(&self) -> String {
        format!(
            "{}/{}/{}/{}",
            self.group.replace('.', "/"),
            self.artifact,
            self.version,
            self.file_name()
        )
    }

    pub fn url(&self) -> String {
        format!("{CENTRAL}/{}", self.repository_path())
    }

    /// Where it goes when downloaded, relative to the plugin's data folder.
    pub fn downloaded(&self) -> String {
        format!("tools/{}", self.repository_path())
    }

    /// The jar on this machine: in the plugin's `data` folder, else in the Maven repository.
    /// One of another size is not it.
    pub fn local(&self, data: Option<&Path>, maven: Option<&Path>) -> Option<PathBuf> {
        [
            data.map(|data| data.join(self.downloaded())),
            maven.map(|maven| maven.join(self.repository_path())),
        ]
        .into_iter()
        .flatten()
        .find(|path| {
            path.metadata()
                .is_ok_and(|m| m.is_file() && m.len() == self.size)
        })
    }
}

/// A tool.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Tool {
    /// What the runner and the plugin's manifest call it.
    pub id: &'static str,
    /// Its name and version, as the console shows them.
    pub title: &'static str,
    /// Shown before it is downloaded.
    pub license: &'static str,
    pub libraries: &'static [Library],
}

/// The tools, by [`Tool::id`].
pub const TOOLS: [Tool; 3] = [
    Tool {
        id: "checkstyle",
        title: "Checkstyle 14.5.0",
        license: "LGPL-2.1-or-later",
        libraries: CHECKSTYLE,
    },
    Tool {
        id: "pmd",
        title: "PMD 7.30.0",
        license: "BSD-style",
        libraries: PMD,
    },
    Tool {
        id: "spotbugs",
        title: "SpotBugs 4.10.5",
        license: "LGPL-2.1",
        libraries: SPOTBUGS,
    },
];

pub fn tool(id: &str) -> Option<&'static Tool> {
    TOOLS.iter().find(|tool| tool.id == id)
}

/// The Maven repository builds use on this machine, given the user's home.
pub fn maven_repository(home: &Path) -> PathBuf {
    let settings = std::fs::read_to_string(home.join(".m2/settings.xml")).unwrap_or_default();
    let configured = settings
        .split_once("<localRepository>")
        .and_then(|(_, rest)| rest.split_once("</localRepository>"))
        .map(|(value, _)| {
            value
                .trim()
                .replace("${user.home}", &home.display().to_string())
        })
        .filter(|value| !value.is_empty());
    configured.map_or_else(|| home.join(".m2/repository"), PathBuf::from)
}

const CHECKSTYLE: &[Library] = &[
    library(
        "com.google.code.findbugs",
        "jsr305",
        "3.0.2",
        "",
        "766ad2a0783f2687962c8ad74ceecc38a28b9f72a2d085ee438b7813e928d0c7",
        19936,
    ),
    library(
        "com.google.guava",
        "failureaccess",
        "1.0.3",
        "",
        "cbfc3906b19b8f55dd7cfd6dfe0aa4532e834250d7f080bd8d211a3e246b59cb",
        10763,
    ),
    library(
        "com.google.guava",
        "guava",
        "33.8.0-jre",
        "",
        "97b79ec3f2c0a6313a0c2df51ce1abdf8907e6531803467b81efcaaf99b35161",
        3070217,
    ),
    library(
        "com.puppycrawl.tools",
        "checkstyle",
        "14.5.0",
        "",
        "9446483b60cfce75a84c53efad13c921ffbf909fc219f560c4c6fd0b001fc417",
        2331204,
    ),
    library(
        "commons-beanutils",
        "commons-beanutils",
        "1.11.0",
        "",
        "9e44ba68ec9a3f21286fa2a8bbb003b735c0f69101bb43144b79f4f8aaa74709",
        246806,
    ),
    library(
        "commons-collections",
        "commons-collections",
        "3.2.2",
        "",
        "eeeae917917144a68a741d4c0dff66aa5c5c5fd85593ff217bced3fc8ca783b8",
        588337,
    ),
    library(
        "commons-logging",
        "commons-logging",
        "1.4.0",
        "",
        "d175dbd751dd782a63bde28c7a039520e971f25e84b79c19b8435edc3603e0dc",
        75828,
    ),
    library(
        "info.picocli",
        "picocli",
        "4.7.7",
        "",
        "f86e30fffd10d2b13b8caa8d4b237a7ee61f2ffccf5b1941de718b765d235bf8",
        417640,
    ),
    library(
        "net.sf.saxon",
        "Saxon-HE",
        "13.1",
        "",
        "91986ee8d80c4bafce10decfff01e618c00bd6368f0103da59b2b88b19cf75d3",
        6259327,
    ),
    library(
        "org.antlr",
        "antlr4-runtime",
        "4.13.2",
        "",
        "dd3e8a13a2d669bf84fb8d834de35ce4875f27157698d206241ec8488aadcaf7",
        326307,
    ),
    library(
        "org.javassist",
        "javassist",
        "3.28.0-GA",
        "",
        "57d0a9e9286f82f4eaa851125186997f811befce0e2060ff0a15a77f5a9dd9a7",
        851531,
    ),
    library(
        "org.reflections",
        "reflections",
        "0.10.2",
        "",
        "938a2d08fe54050d7610b944d8ddc3a09355710d9e6be0aac838dbc04e9a2825",
        130398,
    ),
    library(
        "org.slf4j",
        "slf4j-api",
        "2.0.20",
        "",
        "7e1446499b359675d8aabe6af2de86b85e72ae8a2a932c0b40d0e5ba57097439",
        70255,
    ),
    library(
        "org.slf4j",
        "slf4j-simple",
        "2.0.20",
        "",
        "8e701404786a4f87219d39d4853c86dfe4e86ae99376a39749df6c08e75022e0",
        15705,
    ),
    library(
        "org.xmlresolver",
        "xmlresolver",
        "6.1.0",
        "",
        "bf787a469cfc591e3a896dc8ef388c2c8bce11500cc7d37aed16113728382033",
        181738,
    ),
    library(
        "org.xmlresolver",
        "xmlresolver",
        "6.1.0",
        "data",
        "1d6e4db99401ae8ba3c390ab7cb4d794a46084e1a36bdcafae91e2338e7c5b0d",
        1096064,
    ),
];

const PMD: &[Library] = &[
    library(
        "com.github.oowekyala.ooxml",
        "nice-xml-messages",
        "3.1",
        "",
        "0b4ceb5b8362d43c9c6c49b1bd57f1c5da54d3c5c7c305fa39c0a04462bb4799",
        48648,
    ),
    library(
        "com.google.code.gson",
        "gson",
        "2.15.0",
        "",
        "96d3dd843dc2911de01cdabcd50064cb9e860353102a0a78c96fd833d396fc7d",
        316396,
    ),
    library(
        "commons-io",
        "commons-io",
        "2.22.0",
        "",
        "2b9a7b1f726fb86216dbd2c8321eabe0221dbd5b1be81c18e1cb53811b104758",
        609182,
    ),
    library(
        "net.sf.saxon",
        "Saxon-HE",
        "12.10",
        "",
        "b571af282f25d7301059f788b9a149aab8b5cdc14ef3d212dc5425d3dcbb9a97",
        5793277,
    ),
    library(
        "net.sourceforge.pmd",
        "pmd-core",
        "7.30.0",
        "",
        "73ed5784d49506129741c00985c118c3c9ea962362d4648a9f5aff402e1afd8d",
        1010252,
    ),
    library(
        "net.sourceforge.pmd",
        "pmd-java",
        "7.30.0",
        "",
        "0668fe216ababa2f2484805275f87bff032de8b2ad61de7c9cdec9e1a117ce6a",
        1920307,
    ),
    library(
        "org.antlr",
        "antlr4-runtime",
        "4.13.2",
        "",
        "dd3e8a13a2d669bf84fb8d834de35ce4875f27157698d206241ec8488aadcaf7",
        326307,
    ),
    library(
        "org.apache.commons",
        "commons-lang3",
        "3.22.0",
        "",
        "2ea88052c8662bf51874f4159467ba24b040b22dfd54d2596e11936896c76192",
        764703,
    ),
    library(
        "org.ow2.asm",
        "asm",
        "9.11.1",
        "",
        "ae4e6e10d59d0a1500317764b21881ad883f8550e33c66e6142f7032c6fb566c",
        131138,
    ),
    library(
        "org.pcollections",
        "pcollections",
        "4.0.2",
        "",
        "2bbeef5797a241300c4f7513cd546239629ed7deda4fc0c31df90bb95f5f13ef",
        73718,
    ),
    library(
        "org.slf4j",
        "jul-to-slf4j",
        "1.7.36",
        "",
        "9e641fb142c5f0b0623d6222c09ea87523a41bf6bed48ac79940724010b989de",
        4519,
    ),
    library(
        "org.slf4j",
        "slf4j-api",
        "1.7.36",
        "",
        "d3ef575e3e4979678dc01bf1dcce51021493b4d11fb7f1be8ad982877c16a1c0",
        41125,
    ),
    library(
        "org.slf4j",
        "slf4j-nop",
        "1.7.36",
        "",
        "c214958b07816cb4412b30c7bdbd4308ffdc6ba2a83767b8f3a9229cbd9274d6",
        3946,
    ),
    library(
        "org.xmlresolver",
        "xmlresolver",
        "5.3.3",
        "",
        "1fe4d5b92f708dcdb82dbce12919e0171e6b5ca62c6dca6220483625098feb5f",
        167889,
    ),
    library(
        "org.xmlresolver",
        "xmlresolver",
        "5.3.3",
        "data",
        "b0c487ad2f3e558be8d829c916d2458d10aca6a5bafa7a4d0524b70845e48a5c",
        1033122,
    ),
];

const SPOTBUGS: &[Library] = &[
    library(
        "com.github.spotbugs",
        "spotbugs",
        "4.10.5",
        "",
        "8d0af71a88a5324fbe10909cc2ac4145a358c9af52fd6f796bdc0b0e42c7665f",
        4000319,
    ),
    library(
        "com.github.spotbugs",
        "spotbugs-annotations",
        "4.10.5",
        "",
        "2f28af17ad61a7daad0f3df070198c4a5807d3ffd98a5408f670cd19fc2dce84",
        14854,
    ),
    library(
        "com.google.code.findbugs",
        "jsr305",
        "3.0.2",
        "",
        "766ad2a0783f2687962c8ad74ceecc38a28b9f72a2d085ee438b7813e928d0c7",
        19936,
    ),
    library(
        "com.google.code.gson",
        "gson",
        "2.14.0",
        "",
        "2cbd119bf1961c28788310963dc80ba65f58cdeec1dd139c8bdb1240faa2c36f",
        313604,
    ),
    library(
        "commons-io",
        "commons-io",
        "2.22.0",
        "",
        "2b9a7b1f726fb86216dbd2c8321eabe0221dbd5b1be81c18e1cb53811b104758",
        609182,
    ),
    library(
        "jaxen",
        "jaxen",
        "2.0.6",
        "",
        "3e2a755b283fd492fa4be204294c7abb7cd63ac94fb366baab9c7bb9afb00b6d",
        225431,
    ),
    library(
        "net.sf.saxon",
        "Saxon-HE",
        "12.10",
        "",
        "b571af282f25d7301059f788b9a149aab8b5cdc14ef3d212dc5425d3dcbb9a97",
        5793277,
    ),
    library(
        "org.apache.bcel",
        "bcel",
        "6.13.0",
        "",
        "a37a65752e861c07d313ca47bef0eb75bf7643152c82ca54c4f42d036850b4fb",
        754682,
    ),
    library(
        "org.apache.commons",
        "commons-lang3",
        "3.21.0",
        "",
        "a2af247ec4db6eb8947e18e23e0433e4871a7c5d0a40e1f92e46ede54ae1defe",
        749083,
    ),
    library(
        "org.apache.commons",
        "commons-text",
        "1.15.0",
        "",
        "58d2da30f058512a1e7f914e39241deca4dff5c27a085b4ed2faa9e7208067f6",
        264873,
    ),
    library(
        "org.apache.logging.log4j",
        "log4j-api",
        "2.26.1",
        "",
        "f1810a4704ccce019d02bba029dc02a4f2ac0c997f647b465e7d409c1927f822",
        351428,
    ),
    library(
        "org.apache.logging.log4j",
        "log4j-core",
        "2.26.1",
        "",
        "2ec8c3bf5a6d7c89be8620116a2fc973f7dda1ad0261ad393c4d4726edfd3dcb",
        2015459,
    ),
    library(
        "org.dom4j",
        "dom4j",
        "2.2.0",
        "",
        "3fae79e081096e1410645eb3557c63b79ca266d510ab479889511109becd1690",
        331953,
    ),
    library(
        "org.ow2.asm",
        "asm",
        "9.11",
        "",
        "5fe3b469b8646e5bc53a897840952d63b712d4923d2a7a26aebc585f1fec7676",
        131056,
    ),
    library(
        "org.ow2.asm",
        "asm-analysis",
        "9.11",
        "",
        "a1421c20978ca0a330f241b17923a751a23fb1c9423fda1aba7591bb086b01d8",
        39663,
    ),
    library(
        "org.ow2.asm",
        "asm-commons",
        "9.11",
        "",
        "fcff37e6a0227a9f5ee81a7c07f51249307fa15889b56a359ae6f773c164c22b",
        77917,
    ),
    library(
        "org.ow2.asm",
        "asm-tree",
        "9.11",
        "",
        "da8ad24d0bf7efb0674a906f59a7d441692b641718371f3bce6762b191a169fd",
        51954,
    ),
    library(
        "org.ow2.asm",
        "asm-util",
        "9.11",
        "",
        "d5a23a677f31b8a7d2419895906e1fcbd9ac995beffb20944c8610c1bc377609",
        98078,
    ),
    library(
        "org.slf4j",
        "slf4j-api",
        "2.0.20",
        "",
        "7e1446499b359675d8aabe6af2de86b85e72ae8a2a932c0b40d0e5ba57097439",
        70255,
    ),
    library(
        "org.xmlresolver",
        "xmlresolver",
        "5.3.3",
        "",
        "1fe4d5b92f708dcdb82dbce12919e0171e6b5ca62c6dca6220483625098feb5f",
        167889,
    ),
    library(
        "org.xmlresolver",
        "xmlresolver",
        "5.3.3",
        "data",
        "b0c487ad2f3e558be8d829c916d2458d10aca6a5bafa7a4d0524b70845e48a5c",
        1033122,
    ),
];

#[cfg(test)]
#[path = "tools_test.rs"]
mod tests;
