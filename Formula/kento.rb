class Kento < Formula
  desc "Specification-first DTCG 2025.10 design token compiler in Rust"
  homepage "https://tamesystems.github.io/kento/"
  version "0.2.0"
  license any_of: ["MIT", "Apache-2.0"]

  on_macos do
    if Hardware::CPU.arm?
      url "https://github.com/tamesystems/kento/releases/download/v0.2.0/kento-aarch64-apple-darwin.tar.gz"
      sha256 "154d71f372d7f6415dffdbd0f06d02381c9039bd5115a56e8147de3320b057e1"
    else
      url "https://github.com/tamesystems/kento/releases/download/v0.2.0/kento-x86_64-apple-darwin.tar.gz"
      sha256 "0fe5898ed4ca78ac80b50bfd7faa2062bb3fdcf1f2165d065af7ebf18171600a"
    end
  end

  on_linux do
    if Hardware::CPU.intel?
      url "https://github.com/tamesystems/kento/releases/download/v0.2.0/kento-x86_64-unknown-linux-gnu.tar.gz"
      sha256 "cea918a9295b5c8bbc300cf92fceff500bea2cd6b1c2fb47cafbde2fba8d5405"
    end
  end

  def install
    bin.install "kento"
  end

  test do
    assert_match version.to_s, shell_output("#{bin}/kento --version")
  end
end
