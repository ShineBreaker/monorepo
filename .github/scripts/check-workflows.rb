# 校验 workflow：YAML 可解析、顶层 GIT_DEFAULT_HASH 为 sha256、
# run 步骤裸引用的项目文件必须存在于该步骤的工作目录。
# 只能发现裸引用项目专有路径的遗漏，不检查：带 apps/... 前缀的路径、以 / 结尾的目标、
# 无扩展名的裸目录名、$(...) 子 shell 内的 cd，以及 pwsh 步骤。
# 用法：check-workflows.rb [文件...]，缺省检查全部 workflow 与本地 Action。

require "set"
require "yaml"

ROOT = File.expand_path("../..", __dir__)
SEPARATORS = " \t\n;|&()<>".freeze
# 含这些字符的 token 不是可判定的相对路径。
OPAQUE = /[\\'"`$*?{}\[\]<>!,:%^~=~]/
WORKSPACE = "${{github.workspace}}".freeze

def tracked?(path)
  system("git", "-C", ROOT, "cat-file", "-e", "HEAD:#{path}", err: File::NULL)
end

# 目录在 HEAD 中的直接子项名。
def top_level_names(path)
  output = `git -C "#{ROOT}" ls-tree --name-only "HEAD:#{path}"`
  abort("check-workflows: git ls-tree 失败：#{path}") unless $?.success?
  output.lines.map(&:chomp)
end

# 项目目录顶层有、仓库根没有的名字：裸引用它们时，工作目录必须是对应项目。
def project_only_names
  root_names = top_level_names("")
  paths = File.read(File.join(ROOT, "tooling/project-matrix.toml")).scan(/^path = "(.+)"$/).flatten
  (paths.flat_map { |path| top_level_names(path) } - root_names).to_set
end

# heredoc 正文不是命令：start 指向 << 之后，返回 [标记结束位置, 结束行最后一个字符的下标]。
def heredoc_bounds(text, start)
  start += 1 if "-~".include?(text[start])
  quote = text[start]
  if quote == "'" || quote == '"'
    stop = text.index(quote, start + 1) || text.length
    marker = text[(start + 1)...stop]
  else
    stop = start
    stop += 1 while stop < text.length && !" \t\n;|&)".include?(text[stop])
    marker = text[start...stop]
  end
  closing = text.index(/\n[ \t]*#{Regexp.escape(marker)}[ \t]*(?=\n|\z)/, stop)
  return [stop, text.length] unless closing
  line_end = text.index("\n", closing + 1)
  [stop, line_end ? line_end - 1 : text.length - 1]
end

# 把 shell 文本切成 token：空白与 ; | & ( ) < > 分隔；双引号内容、注释、heredoc 正文和重定向目标
# 不产出 token；单引号内容递归切分，以覆盖 bash -c '...' 里的路径。
def shell_tokens(text, redirect = false, out = [])
  word = +""
  flush = lambda do
    next if word.empty?
    out << word.dup unless redirect
    redirect = false
    word.clear
  end
  index = 0
  while index < text.length
    char = text[index]
    if char == "<" && text[index + 1] == "<" && text[index + 2] != "<" && word.empty?
      flush.call
      stop, index = heredoc_bounds(text, index + 2)
      shell_tokens(text[stop...(text.index("\n", stop) || text.length)], redirect, out)
      redirect = false
    elsif char == ">"
      flush.call
      redirect = true
    elsif SEPARATORS.include?(char)
      flush.call
    elsif char == "#" && word.empty?
      index = text.index("\n", index) || text.length
    elsif char == '"' || char == "'"
      flush.call
      closing = text.index(char, index + 1) || text.length
      shell_tokens(text[(index + 1)...closing], redirect, out) if char == "'"
      redirect = false
      index = closing
    else
      word << char
    end
    index += 1
  end
  flush.call
  out
end

# 步骤的工作目录，返回相对仓库根的目录（"" 为根）；含其它表达式或为绝对路径时返回 nil，不做判断。
def working_directory(document, job, step)
  value = step["working-directory"] || job.dig("defaults", "run", "working-directory") || document.dig("defaults", "run", "working-directory")
  return "" unless value.is_a?(String)
  compact = value.strip.gsub(/\s+/, "").delete_prefix("$GITHUB_WORKSPACE")
  if compact.include?("${{")
    return nil unless compact == WORKSPACE || compact.start_with?("#{WORKSPACE}/")
    compact = compact.delete_prefix(WORKSPACE)
  end
  return nil if compact.start_with?("/")
  compact.delete_prefix("/").chomp("/")
end

def check_step(path, job_name, label, script, cwd, names, errors)
  tokens = shell_tokens(script)
  tokens.each_with_index do |token, index|
    if token == "cd" && (target = tokens[index + 1]) && !target.start_with?("-") && !OPAQUE.match?(target)
      cwd = File.absolute_path(target, "/#{cwd}")[1..]
      next
    end
    next if token.end_with?("/") || token.start_with?("-") || OPAQUE.match?(token)
    name = token.delete_prefix("./").split("/").first
    next unless names.include?(name) && (token.include?("/") || name.include?("."))
    relative = token.delete_prefix("./")
    next if tracked?(File.join(cwd, relative))
    errors << "#{path}: #{job_name} › #{label}: #{relative} 不存在于 #{cwd.empty? ? "仓库根" : cwd}"
  end
end

def check_file(path, names, errors)
  document = YAML.safe_load(File.read(path), aliases: true)
  return unless document.is_a?(Hash) && !document.key?("runs")
  path = path.delete_prefix("#{ROOT}/")
  errors << "#{path}: 顶层 GIT_DEFAULT_HASH 必须是 sha256" unless document.dig("env", "GIT_DEFAULT_HASH") == "sha256"
  (document["jobs"] || {}).each do |job_name, job|
    (job["steps"] || []).each_with_index do |step, index|
      next unless step["run"]
      # pwsh 的词法与 bash 不同，这里的规则不适用
      next if step["shell"].to_s.match?(/\A(pwsh|powershell)/)
      cwd = working_directory(document, job, step)
      next if cwd.nil?
      check_step(path, job_name, step["name"] || "step #{index + 1}", step["run"], cwd, names, errors)
    end
  end
rescue Psych::Exception => error
  errors << "#{path.delete_prefix("#{ROOT}/")}: YAML 解析失败：#{error.message}"
end

paths = ARGV.empty? ? Dir[File.join(ROOT, ".github/workflows/*.yml"), File.join(ROOT, ".github/actions/*/action.yml")] : ARGV
errors = []
names = project_only_names
paths.each { |path| check_file(path, names, errors) }
if errors.any?
  warn errors.map { |error| "check-workflows: #{error}" }.join("\n")
  exit 1
end
puts "workflow YAML、SHA-256 环境与项目工作目录校验通过"
