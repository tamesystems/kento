class Kento < Formula
  desc "Specification-first DTCG 2025.10 design token compiler in Rust"
  homepage "https://tamesystems.github.io/kento/"
  version "0.1.0"
  license any_of: ["MIT", "Apache-2.0"]

  on_macos do
    if Hardware::CPU.arm?
      url "https://github.com/tamesystems/kento/releases/download/v0.1.0/kento-aarch64-apple-darwin.tar.gz"
      sha256 "12dfdd37ab463c3162e5dee883d9784421f703439b569f6749b6844cdf63768b"
    else
      url "https://github.com/tamesystems/kento/releases/download/v0.1.0/kento-x86_64-apple-darwin.tar.gz"
      sha256 "24ad26b6105e5f4e620e570125e3b13fb8b4481b4429a0617592579328674b13"
    end
  end

  on_linux do
    if Hardware::CPU.intel?
      url "https://github.com/tamesystems/kento/releases/download/v0.1.0/kento-x86_64-unknown-linux-gnu.tar.gz"
      sha256 "cc35364bf0cafefe3e02a888d6cc03b1963b32de519532f7f77e851776be168c"
    end
  end

  def install
    bin.install "kento"
  end

  test do
    assert_match version.to_s, shell_output("#{bin}/kento --version")
  end
end
