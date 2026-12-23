//! The instructions of a Dockerfile.

/// An instruction: its form and its options.
#[derive(Debug, Clone, Copy)]
pub struct Known {
    pub name: &'static str,
    pub form: &'static str,
    pub options: &'static [&'static str],
}

const fn known(name: &'static str, form: &'static str, options: &'static [&'static str]) -> Known {
    Known {
        name,
        form,
        options,
    }
}

/// In the order files usually have them.
pub const INSTRUCTIONS: &[Known] = &[
    known(
        "FROM",
        "FROM [--platform=<platform>] <image>[:<tag>|@<digest>] [AS <name>]",
        &["--platform="],
    ),
    known("ARG", "ARG <name>[=<default>] …", &[]),
    known("ENV", "ENV <name>=<value> …", &[]),
    known("WORKDIR", "WORKDIR <path>", &[]),
    known(
        "COPY",
        "COPY [--from=<stage>] [--chown=<user>:<group>] [--chmod=<mode>] <source>… <target>",
        &[
            "--from=",
            "--chown=",
            "--chmod=",
            "--link",
            "--parents",
            "--exclude=",
        ],
    ),
    known(
        "ADD",
        "ADD [--checksum=<hash>] [--chown=<user>:<group>] [--chmod=<mode>] <source>… <target>",
        &[
            "--checksum=",
            "--chown=",
            "--chmod=",
            "--link",
            "--keep-git-dir=",
            "--unpack=",
            "--exclude=",
        ],
    ),
    known(
        "RUN",
        "RUN [--mount=type=<type>,…] <command>",
        &["--mount=type=", "--network=", "--security="],
    ),
    known("EXPOSE", "EXPOSE <port>[/<protocol>] …", &[]),
    known("VOLUME", "VOLUME <path> …", &[]),
    known("USER", "USER <user>[:<group>]", &[]),
    known("LABEL", "LABEL <key>=<value> …", &[]),
    known(
        "HEALTHCHECK",
        "HEALTHCHECK [--interval=<time>] [--timeout=<time>] [--retries=<count>] CMD <command> | NONE",
        &[
            "--interval=",
            "--timeout=",
            "--start-period=",
            "--start-interval=",
            "--retries=",
        ],
    ),
    known("SHELL", "SHELL [\"<program>\", \"<argument>\", …]", &[]),
    known("STOPSIGNAL", "STOPSIGNAL <signal>", &[]),
    known("ONBUILD", "ONBUILD <instruction>", &[]),
    known(
        "ENTRYPOINT",
        "ENTRYPOINT [\"<program>\", \"<argument>\", …]",
        &[],
    ),
    known("CMD", "CMD [\"<program>\", \"<argument>\", …]", &[]),
    known("MAINTAINER", "MAINTAINER <name>", &[]),
];
