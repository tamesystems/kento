class Kento < Formula
  desc "Specification-first DTCG 2025.10 design token compiler in Blood"
  homepage "https://tamesystems.github.io/kento/"
  version "0.6.0"
  license any_of: ["MIT", "Apache-2.0"]

  on_macos do
    if Hardware::CPU.arm?
      url "https://github.com/tamesystems/kento/releases/download/v0.6.0/kento-aarch64-apple-darwin.tar.gz"
      sha256 "d4f2422e957c5d48dd0f0eea4a0d2f503344b13d62dc4c2e3afd64f13eb06fde"
    else
      url "https://github.com/tamesystems/kento/releases/download/v0.6.0/kento-x86_64-apple-darwin.tar.gz"
      sha256 "24da2126dc513c607baeba800c92d61d4bb89be32f7f986c986822eda1cc7d0f"
    end
  end

  on_linux do
    if Hardware::CPU.intel?
      url "https://github.com/tamesystems/kento/releases/download/v0.6.0/kento-x86_64-unknown-linux-gnu.tar.gz"
      sha256 "6380fd7ca73c0536f6f40a44e294958af25e8f170f8ee9f20d42904aea8b2f7b"
    end
  end

  def install
    bin.install "kento"
  end

  test do
    assert_match "usage: kento", shell_output("#{bin}/kento --help 2>&1")
  end
end
