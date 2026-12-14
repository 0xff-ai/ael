version = ARGV.fetch(0)
abort "Expected a stable version" unless version.match?(/\A\d+\.\d+\.\d+\z/)

checksums = {}
STDIN.each_line do |line|
  digest, path = line.split
  checksums[File.basename(path)] = digest if digest.match?(/\A[0-9a-f]{64}\z/)
end

puts DATA.read.gsub("@VERSION@", version).gsub(/@SHA256\(([^)]+)\)@/) { checksums.fetch($1) }

__END__
class Ael < Formula
  desc "Verify repository specifications against source code"
  homepage "https://ael.sh/"
  version "@VERSION@"
  license "Apache-2.0"

  on_macos do
    on_arm do
      url "https://github.com/0xff-ai/ael/releases/download/v#{version}/ael-aarch64-apple-darwin.tar.gz"
      sha256 "@SHA256(ael-aarch64-apple-darwin.tar.gz)@"
    end
    on_intel do
      url "https://github.com/0xff-ai/ael/releases/download/v#{version}/ael-x86_64-apple-darwin.tar.gz"
      sha256 "@SHA256(ael-x86_64-apple-darwin.tar.gz)@"
    end
  end

  on_linux do
    on_arm do
      url "https://github.com/0xff-ai/ael/releases/download/v#{version}/ael-aarch64-unknown-linux-gnu.tar.gz"
      sha256 "@SHA256(ael-aarch64-unknown-linux-gnu.tar.gz)@"
    end
    on_intel do
      url "https://github.com/0xff-ai/ael/releases/download/v#{version}/ael-x86_64-unknown-linux-gnu.tar.gz"
      sha256 "@SHA256(ael-x86_64-unknown-linux-gnu.tar.gz)@"
    end
  end

  def install
    bin.install "ael"
  end

  test do
    assert_equal "ael #{version}", shell_output("#{bin}/ael --version").strip
  end
end
