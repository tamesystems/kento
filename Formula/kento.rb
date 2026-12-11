class Kento < Formula
  desc "Specification-first DTCG 2025.10 design token compiler in Rust"
  homepage "https://tamesystems.github.io/kento/"
  version "0.2.1"
  license any_of: ["MIT", "Apache-2.0"]

  on_macos do
    if Hardware::CPU.arm?
      url "https://github.com/tamesystems/kento/releases/download/v0.2.1/kento-aarch64-apple-darwin.tar.gz"
      sha256 "81cd7a80436a562082f5c73b1070405823dd758be35528a0c4c637b1b8a13b40"
    else
      url "https://github.com/tamesystems/kento/releases/download/v0.2.1/kento-x86_64-apple-darwin.tar.gz"
      sha256 "5e498757aeaf16ced4289774f91078eff605021ea0babef39f6438015b6c4873"
    end
  end

  on_linux do
    if Hardware::CPU.intel?
      url "https://github.com/tamesystems/kento/releases/download/v0.2.1/kento-x86_64-unknown-linux-gnu.tar.gz"
      sha256 "aef1bba706c69673d504bb7b8b93f7d1aed454d95002ac3d5526e4209ca5eeb6"
    end
  end

  def install
    bin.install "kento"
  end

  test do
    assert_match version.to_s, shell_output("#{bin}/kento --version")
  end
end
