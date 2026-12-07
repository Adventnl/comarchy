#!/usr/bin/ruby
# frozen_string_literal: true

require 'digest'
require 'fileutils'
require 'open3'
require 'shellwords'
require 'tmpdir'

ROOT = File.realpath(__dir__)
TARGET = File.join(ROOT, 'src-tauri', 'target')
CACHE = File.join(TARGET, 'launcher')
LOG = File.join(Dir.home, 'Library', 'Logs', 'Comarchy Launcher.log')
LAUNCHER = File.join(Dir.home, 'Applications', 'Comarchy Launcher.app')
CLI = File.join(ROOT, 'comarchy')
CALLER_DIRECTORY = Dir.pwd
BUILD_INPUTS = %w[src src-tauri public index.html package.json package-lock.json scripts/tauri.mjs scripts/android-runtime
                  vite.config.* tsconfig*.json .npmrc .cargo rust-toolchain*].freeze

def run!(*command, **options)
  return if system(*command, **options)

  abort "Could not run #{command.first}."
end

def fingerprint(paths)
  hash = Digest::SHA256.new
  paths.uniq.sort.each do |path|
    next unless File.file?(path)

    hash.update(path).update("\0").update(Digest::SHA256.file(path).digest)
  end
  hash.update(`/usr/bin/uname -m`).hexdigest
end

def source_fingerprint
  files, status = Open3.capture2('/usr/bin/git', 'ls-files', '-z', '--cached',
                                 '--others', '--exclude-standard', '--', *BUILD_INPUTS)
  abort 'Could not read build inputs from Git.' unless status.success?

  fingerprint(files.split("\0") + Dir.glob('.env{,.local,.production,.production.local}'))
end

def build_app(output, source, messages)
  FileUtils.mkdir_p(File.dirname(LOG))
  messages.puts "Building Comarchy. Build log: #{LOG}"
  File.open(LOG, 'w') do |log|
    dependency_stamp = 'node_modules/.comarchy-dependencies'
    dependencies = fingerprint(%w[package.json package-lock.json .npmrc])
    unless File.executable?('node_modules/.bin/tauri') &&
           File.file?(dependency_stamp) && File.read(dependency_stamp) == dependencies
      abort "Dependency install failed. See #{LOG}" unless system('npm', 'ci', out: log, err: log)
      File.write(dependency_stamp, dependencies)
    end
    built = system({ 'CARGO_TARGET_DIR' => TARGET }, 'npm', 'run', 'tauri', 'build',
                   '--', '--bundles', 'app', '--ci', '--', '--locked', out: log, err: log)
    abort "Build failed. See #{LOG}" unless built
  end
  abort 'Source files changed during the build. Open the launcher again.' unless source == source_fingerprint

  Dir.mktmpdir('build-', CACHE) do |staging|
    release = File.join(staging, 'release')
    FileUtils.mkdir(release)
    bundle = File.join(release, 'Comarchy.app')
    run!('/usr/bin/ditto', File.join(TARGET, 'release/bundle/macos/Comarchy.app'), bundle)
    abort 'The build did not produce a Comarchy executable.' unless app_built?(bundle)

    File.rename(release, output)
  end
end

def app_built?(app)
  File.executable?(File.join(app, 'Contents/MacOS/comarchy'))
end

def close_previous_build(app)
  script = <<~JXA
    ObjC.import('AppKit');
    function run(argv) {
      const apps = $.NSRunningApplication.runningApplicationsWithBundleIdentifier('dev.comarchy.workspace');
      const previous = [];
      for (let i = 0; i < apps.count; i++) {
        const app = apps.objectAtIndex(i);
        const path = ObjC.unwrap(app.bundleURL.URLByResolvingSymlinksInPath.path);
        if (path !== argv[0]) previous.push(app);
      }
      if (!previous.length) return;

      const launcher = Application.currentApplication();
      launcher.includeStandardAdditions = true;
      launcher.activate();
      launcher.displayDialog('Quit and reopen Comarchy to use the new build?', {
        buttons: ['Cancel', 'Restart'], defaultButton: 'Restart', cancelButton: 'Cancel'
      });
      previous.forEach(app => app.terminate);
      for (let i = 0; i < 120; i++) {
        if (previous.every(app => app.terminated)) return;
        delay(0.5);
      }
      throw Error('Quit Comarchy, then open the launcher again.');
    }
  JXA
  error, status = Open3.capture2e('/usr/bin/osascript', '-l', 'JavaScript', '-e', script, app)
  return true if status.success?
  return false if error.include?('(-128)')

  abort error
end

def with_cached_app(messages)
  FileUtils.mkdir_p(CACHE)
  File.open(File.join(CACHE, 'lock'), 'w') do |lock|
    lock.flock(File::LOCK_EX)
    source = source_fingerprint
    output = File.join(CACHE, source)
    app = File.join(output, 'Comarchy.app')
    unless app_built?(app)
      FileUtils.rm_rf(output)
      build_app(output, source, messages)
    end
    yield app, output
  end
end

def launch
  with_cached_app($stdout) do |app, output|
    return unless close_previous_build(app)

    run!('/usr/bin/open', app)
    Dir.glob(File.join(CACHE, '*')).each do |path|
      next if path == output || File.basename(path) !~ /\A[0-9a-f]{64}\z/

      FileUtils.rm_rf(path)
    end
  end
end

def run_cli(args)
  executable = nil
  with_cached_app($stderr) do |app, _output|
    executable = File.join(app, 'Contents/MacOS/comarchy')
  end
  Dir.chdir(CALLER_DIRECTORY)
  exec(executable, *(args.empty? ? ['help'] : args))
end

def install_cli(directory)
  directory = File.expand_path(directory, CALLER_DIRECTORY)
  FileUtils.mkdir_p(directory)
  link = File.join(directory, 'comarchy')
  unless File.symlink?(link) && File.readlink(link) == CLI
    abort "#{link} already exists." if File.exist?(link) || File.symlink?(link)
    File.symlink(CLI, link)
  end
  puts "Installed #{link}"
end

def install_launcher
  command = Shellwords.escape(File.join(ROOT, 'launch.command'))
  command = command.gsub(/[\\"]/) { |character| "\\#{character}" }
  script = <<~APPLESCRIPT
    try
      do shell script "#{command}"
    on error messageText
      activate
      display alert "Comarchy Launcher" message messageText
    end try
  APPLESCRIPT
  FileUtils.mkdir_p(File.dirname(LAUNCHER))
  run!('/usr/bin/osacompile', '-o', LAUNCHER, '-e', script)
  puts "Installed #{LAUNCHER}"
end

ENV['PATH'] = [ENV.fetch('PATH', ''), File.join(Dir.home, '.cargo/bin'),
               '/opt/homebrew/bin', '/usr/local/bin', '/usr/bin', '/bin', '/usr/sbin', '/sbin'].join(':')
Dir.chdir(ROOT)

case ARGV
when [] then launch
when ['--install'] then install_launcher
when ['--install-cli'] then install_cli(File.join(Dir.home, '.local/bin'))
else
  case ARGV.first
  when '--cli' then run_cli(ARGV.drop(1))
  when '--install-cli'
    abort 'Usage: ./launch.command --install-cli [directory]' unless ARGV.length == 2
    install_cli(ARGV[1])
  else abort 'Usage: ./launch.command [--install | --install-cli [directory] | --cli COMMAND]'
  end
end
