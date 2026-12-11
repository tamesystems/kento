class Kento < Formula
  desc "Specification-first DTCG 2025.10 design token compiler in Rust"
  homepage "https://tamesystems.github.io/kento/"
  version "0.1.1"
  license any_of: ["MIT", "Apache-2.0"]

  on_macos do
    if Hardware::CPU.arm?
      url "https://github.com/tamesystems/kento/releases/download/v0.1.1/kento-aarch64-apple-darwin.tar.gz"
      sha256 "296369aeedae9d9b02e0aa419be4d56f7bc15399755563103884520134536642"
    else
      url "https://github.com/tamesystems/kento/releases/download/v0.1.1/kento-x86_64-apple-darwin.tar.gz"
      sha256 "afd89f8b06f401cb6cfa91ef2efcd495a9ea547802449a0bdd626e99503b3951"
    end
  end

  on_linux do
    if Hardware::CPU.intel?
      url "https://github.com/tamesystems/kento/releases/download/v0.1.1/kento-x86_64-unknown-linux-gnu.tar.gz"
      sha256 "f670cb38c5a6f3581ae007c04f6c96adefd9af549c1c8cac3c915f071eebabad"
    end
  end

  def install
    bin.install "kento"
  end

  test do
    assert_match version.to_s, shell_output("#{bin}/kento --version")
  end
end
