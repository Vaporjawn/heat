#!/usr/bin/env bash
# Print the Homebrew formula for a heat release.
# Usage: scripts/make-formula.sh VERSION ARM64_SHA256 X86_64_SHA256 > Formula/heat.rb
set -euo pipefail

if [ "$#" -ne 3 ]; then
  echo "usage: $0 VERSION ARM64_SHA256 X86_64_SHA256" >&2
  exit 2
fi
version="$1"
arm_sha="$2"
x86_sha="$3"
base="https://github.com/Vaporjawn/heat/releases/download/v${version}"

cat <<EOF
class Heat < Formula
  desc "Why is my Mac hot? Thermal pressure, fans and the process tree causing it"
  homepage "https://github.com/Vaporjawn/heat"
  version "${version}"
  license "MIT"

  on_macos do
    on_arm do
      url "${base}/heat-v${version}-aarch64-apple-darwin.tar.gz"
      sha256 "${arm_sha}"
    end
    on_intel do
      url "${base}/heat-v${version}-x86_64-apple-darwin.tar.gz"
      sha256 "${x86_sha}"
    end
  end

  def install
    bin.install "heat"
    generate_completions_from_executable(bin/"heat", "completions", shells: [:bash, :zsh, :fish])
  end

  test do
    assert_match version.to_s, shell_output("#{bin}/heat --version")
    assert_match "pressure", shell_output("#{bin}/heat --json --sample 300")
  end
end
EOF
