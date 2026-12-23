class Kento < Formula
  desc "Specification-first DTCG 2025.10 design token compiler in Blood"
  homepage "https://tamesystems.github.io/kento/"
  version "0.6.0"
  license any_of: ["MIT", "Apache-2.0"]

  on_macos do
    if Hardware::CPU.arm?
      url "https://github.com/tamesystems/kento/releases/download/v0.6.0/kento-aarch64-apple-darwin.tar.gz"
      sha256 "a5011c455852831db294b3594618bd6a5878bc00f0b985a6ad3a3d0058c4db37"
    end
  end

  on_linux do
    if Hardware::CPU.arm?
      url "https://github.com/tamesystems/kento/releases/download/v0.6.0/kento-aarch64-unknown-linux-gnu.tar.gz"
      sha256 "6c18746370bf57cf1470c7e489db900283ec228221fcfc56a6a090c3c9a2b2bf"
    else
      url "https://github.com/tamesystems/kento/releases/download/v0.6.0/kento-x86_64-unknown-linux-gnu.tar.gz"
      sha256 "e71dad980755401eb588d5773ed5fdce0a390df4003c012da2bcb2b5a4361cff"
    end
  end

  def install
    bin.install "kento"
  end

  test do
    assert_match "usage: kento", shell_output("#{bin}/kento --help 2>&1")
  end
end
