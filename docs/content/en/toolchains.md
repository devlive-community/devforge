## Manage toolchains

Open Settings → Toolchains. Plugins contribute detection and downloads for JDKs and build tools such as Maven and Gradle. Detect installations on this machine or choose a version to download. JDK downloads also let you choose a vendor.

Each tool kind can have a default version. A project with an explicit requirement uses the matching version where available. At the top of each kind, **This project uses** sets the version of the project in the window whatever its files ask for; programs, tests, builds and the language service use it. Removing an entry forgets the toolchain without deleting its installation folder.

## Follow downloads and imports

Toolchain installation resolves the download, fetches it, unpacks it, and verifies it. Read progress in the background tasks panel. Some Java services prepare their own runtime. After selecting a project JDK, allow background dependency resolution and language-service preparation to finish.

## Configure network access

Settings → Network includes environment and manual proxies, proxy exceptions, extra certificate authorities, preset and custom mirrors, and download rate limits. Use the network check to confirm connectivity.

Toolchain and plugin downloads have their own sources and verification data. When a download fails, start with the relevant resource and task message.

See [Toolchains](../../plugins/toolchains/) and [Java and build tools](../java/).
