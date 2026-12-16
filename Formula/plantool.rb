class Plantool < Formula
  desc "Research, plan and implement with your coding agent, reviewed in the browser"
  homepage "https://github.com/amritghimire/plantool"
  version "0.1.16"
  license "MIT"

  on_macos do
    on_arm do
      url "https://github.com/amritghimire/plantool/releases/download/0.1.16/plantool-darwin-arm64.tar.gz"
      sha256 "fd71b4a4d1f1c4295a83dca52f6546bd524f97bf7e2597e594908ba863db3e6c"
    end
    on_intel do
      url "https://github.com/amritghimire/plantool/releases/download/0.1.16/plantool-darwin-x64.tar.gz"
      sha256 "174d2b4372addcc4a4592c2e7aad9b0e9f190441343a4f3256a8725d77004d14"
    end
  end

  on_linux do
    on_arm do
      url "https://github.com/amritghimire/plantool/releases/download/0.1.16/plantool-linux-arm64.tar.gz"
      sha256 "ffdf5f9259f2c10a400ad6a6ce50b8f07ec6f0c2dce2d293d2d84c179f3e85ae"
    end
    on_intel do
      url "https://github.com/amritghimire/plantool/releases/download/0.1.16/plantool-linux-x64.tar.gz"
      sha256 "3e6ae8a6f622067cb66e7383231f3ef84462e4a39ea3e26c1ab17a10bbe28b7d"
    end
  end

  def install
    bin.install "plantool"
  end

  test do
    assert_match "plantool", shell_output("#{bin}/plantool --version")
  end
end
