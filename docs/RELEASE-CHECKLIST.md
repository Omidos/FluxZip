# Release checklist

Every release must keep the application, repository documentation and the public product website in sync.

## Before publishing

- [ ] Pull the current main branch; confirm the version in all manifests, lockfiles, installer metadata and displayed About/version labels.
- [ ] Run the Rust, frontend and platform-specific acceptance tests; record the exact commit and CI run. Distinguish built packages, installed GUI results and physical-device tests.
- [ ] Update README, changelog/release notes, user documentation, roadmap and verification matrix. Describe only implemented functions; clearly label known limitations and remaining tests.
- [ ] Refresh screenshots using the current application UI on each platform (Windows, macOS, Linux, Android). Label simulated platform/data previews when physical screenshots are not available. Review the visuals at desktop and mobile widths.
- [ ] Update the website feature descriptions, platform gallery, workflow examples and links to the documentation. Do not link installers that do not yet exist.
- [ ] Verify installed package behavior, persistent Android signing certificate, published artifact names, checksums and provenance. Do not publish a candidate that fails the gate.

## After publishing

- [ ] Confirm the release is available on GitHub and all expected installers and SHA-256 files resolve.
- [ ] Update README and the product website download buttons to the verified release; retain an explicit link to the previous version where useful.
- [ ] Verify the actual deployed website, including all platform downloads, documentation links, image tabs, mobile layout and release label.
- [ ] Record the verification evidence and deliver the release and direct APK links with any remaining hardware-test limitations.

Never fabricate benchmark results or equate a successful build with physical-device verification.
