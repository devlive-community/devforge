# Tells the IDE's test tree about each test: a line of `##devforge-test` and JSON. Loaded before
# the tests, with Minitest, test-unit (DEVFORGE_TESTS=test-unit) or RSpec, which it is a
# formatter for.
require 'json'

module DevforgeTests
  OUT = $stdout.dup
  OUT.sync = true

  def self.tell(event)
    $stdout.flush
    OUT.puts "##devforge-test #{JSON.generate(event.compact)}"
  end

  # The classes whose tests are run, each a suite.
  class Classes
    def initialize
      @failed = {}
    end

    def start(type, name)
      file, = place(type, name)
      unless @failed.key?(type)
        @failed[type] = false
        tell(event: 'started', id: type.name, name: type.name, kind: 'suite', location: { file: file, class: type.name, test: '' })
      end
      tell(event: 'started', id: "#{type.name}##{name}", parent: type.name, name: name, kind: 'test', location: { file: file, class: type.name, test: name })
    end

    def finish(type, name, status, seconds, message = nil, trace = nil)
      @failed[type] = true if status == 'failed'
      first = message.to_s.lines.map(&:strip).find { |line| !line.empty? }
      tell(event: 'finished', id: "#{type.name}##{name}", status: status, millis: (seconds.to_f * 1000).round, message: first, trace: trace)
    end

    def close
      @failed.each { |type, failed| tell(event: 'finished', id: type.name, status: failed ? 'failed' : 'passed') }
    end

    private

    def place(type, name)
      type.instance_method(name).source_location
    rescue NameError
      nil
    end

    def tell(event)
      DevforgeTests.tell(event)
    end
  end

  # What the programs that run the tests need not tell of.
  def self.trace(lines)
    own = File.expand_path(__FILE__)
    (lines || []).reject { |line| line.start_with?(own) || line =~ %r{/(minitest|test-unit|test/unit|rspec)[-/]} }
  end
end

if ENV['DEVFORGE_TESTS'] == 'test-unit'
  require 'test/unit'
  require 'test/unit/ui/testrunner'

  class DevforgeTests::Runner < Test::Unit::UI::TestRunner
    def attach_to_mediator
      classes = DevforgeTests::Classes.new
      faults = {}
      began = {}
      test = nil
      @mediator.add_listener(Test::Unit::TestCase::STARTED_OBJECT) do |it|
        test = it
        began[it] = Process.clock_gettime(Process::CLOCK_MONOTONIC)
        classes.start(it.class, it.method_name)
      end
      @mediator.add_listener(Test::Unit::TestResult::FAULT) { |fault| (faults[test] ||= []) << fault }
      @mediator.add_listener(Test::Unit::TestCase::FINISHED_OBJECT) do |it|
        took = Process.clock_gettime(Process::CLOCK_MONOTONIC) - began[it]
        found = faults.delete(it) || []
        failed = found.select { |fault| fault.is_a?(Test::Unit::Failure) || fault.is_a?(Test::Unit::Error) }
        skipped = found.any? { |fault| fault.is_a?(Test::Unit::Pending) || fault.is_a?(Test::Unit::Omission) }
        status = failed.any? ? 'failed' : skipped ? 'skipped' : 'passed'
        fault = failed.first || found.first
        lines = fault && fault.respond_to?(:backtrace) ? fault.backtrace : fault && fault.location
        trace = fault && ([fault.message] + DevforgeTests.trace(Array(lines))).join("\n")
        classes.finish(it.class, it.method_name, status, took, fault && fault.message, trace)
      end
      @mediator.add_listener(Test::Unit::UI::TestRunnerMediator::FINISHED) { classes.close }
    end
  end
  Test::Unit::AutoRunner.register_runner(:devforge) { DevforgeTests::Runner }
elsif ENV['DEVFORGE_TESTS'] == 'minitest'
  begin
    require 'minitest'
  rescue LoadError
    warn 'Minitest was not found'
  end

  if defined?(Minitest)
    class DevforgeTests::Reporter < Minitest::AbstractReporter
      def start
        @classes = DevforgeTests::Classes.new
      end

      def prerecord(type, name)
        @classes.start(type, name)
      end

      def record(result)
        type = result.respond_to?(:klass) ? Object.const_get(result.klass) : result.class
        failure = result.failure
        status = result.skipped? ? 'skipped' : result.passed? ? 'passed' : 'failed'
        error = failure.respond_to?(:error) ? failure.error : failure
        trace = error && ([failure.message.lines.first(40).join.strip] + DevforgeTests.trace(error.backtrace)).uniq.join("\n")
        @classes.finish(type, result.name, status, result.time, failure && failure.message, trace)
      end

      def report
        @classes.close
      end
    end

    module Minitest
      def self.plugin_devforge_init(_options)
        reporter << DevforgeTests::Reporter.new
      end
    end
    Minitest.respond_to?(:register_plugin) ? Minitest.register_plugin('devforge') : Minitest.extensions << 'devforge'
  end
end

if defined?(RSpec::Core)
  class DevforgeTests::Formatter
    RSpec::Core::Formatters.register self, :example_group_started, :example_group_finished, :example_started, :example_passed, :example_failed, :example_pending

    def initialize(_output)
      @failed = {}
    end

    def example_group_started(notification)
      group = notification.group
      above = group.parent_groups[1]
      DevforgeTests.tell(event: 'started', id: group.id, parent: above && above.id, name: group.description, kind: 'suite', location: location(group.metadata, path(group)))
    end

    def example_group_finished(notification)
      group = notification.group
      DevforgeTests.tell(event: 'finished', id: group.id, status: @failed[group.id] ? 'failed' : 'passed')
    end

    def example_started(notification)
      example = notification.example
      group = example.example_group
      DevforgeTests.tell(event: 'started', id: example.id, parent: group.id, name: example.description, kind: 'test', location: location(example.metadata, path(group) + [example.description]))
    end

    def example_passed(notification)
      finish(notification.example, 'passed')
    end

    def example_pending(notification)
      finish(notification.example, 'skipped', notification.example.execution_result.pending_message)
    end

    def example_failed(notification)
      example = notification.example
      example.example_group.parent_groups.each { |group| @failed[group.id] = true }
      message = example.exception.message
      finish(example, 'failed', message, ([message.strip] + DevforgeTests.trace(example.exception.backtrace)).join("\n"))
    end

    private

    def path(group)
      group.parent_groups.reverse.map(&:description)
    end

    def location(metadata, names)
      { file: metadata[:absolute_file_path], names: names }
    end

    def finish(example, status, message = nil, trace = nil)
      first = message.to_s.lines.map(&:strip).find { |line| !line.empty? }
      took = example.execution_result.run_time
      DevforgeTests.tell(event: 'finished', id: example.id, status: status, millis: (took.to_f * 1000).round, message: first, trace: trace)
    end
  end
end
