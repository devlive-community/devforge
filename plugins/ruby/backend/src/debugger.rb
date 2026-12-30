# The part of the debugger that is in the program: Ruby loads it first (RUBYOPT). It listens on a
# local port, stops the program by a trace of its lines, and tells what is there. It hears one
# command a line and tells one line of JSON, which it writes itself: a gem loaded here would keep
# Bundler from loading the version the project asks for.
module DevforgeDebugger
  PORT = ENV['DEVFORGE_RUBY_PORT'].to_i
  FLAG = ENV['DEVFORGE_RUBY_FLAG'].to_s
  MOST = 1000
  WINDOWS = RUBY_PLATFORM.match?(/mingw|mswin/)

  # A method or block of the project's that runs, with its variables.
  Entry = Struct.new(:kind, :name, :path, :line, :binding)
  Frame = Struct.new(:name, :path, :line, :binding)
  Step = Struct.new(:how, :depth, :thread, :path)

  @breakpoints = {}
  @lines = Hash.new(0)
  @mine = {}
  @names = {}
  @stops = Mutex.new
  @commands = Queue.new
  @raised = false

  class << self
    def start
      # A Ruby that a debugged one starts is not debugged itself.
      File.rename(FLAG, "#{FLAG}.on")
      File.delete("#{FLAG}.on")
      verbose, $VERBOSE = $VERBOSE, nil
      require 'socket'
      require 'rbconfig'
      $VERBOSE = verbose
      server = TCPServer.new('127.0.0.1', PORT)
      $stderr.puts "Debugger listening on 127.0.0.1:#{PORT}"
      $stderr.flush
      @ide = server.accept
      server.close
      @ide.setsockopt(Socket::IPPROTO_TCP, Socket::TCP_NODELAY, 1)
      @ide.read(1)
      trace
      begun = Queue.new
      @listener = Thread.new { listen(begun) }
      @listener.report_on_exception = false
      begun.pop
      pid = Process.pid
      at_exit { @ide.close if Process.pid == pid && !@ide.closed? }
      @calls.enable
      follow
    rescue Errno::ENOENT
      nil
    end

    private

    # ---- Telling ----

    def json(value)
      case value
      when Hash then "{#{value.reject { |_, one| one.nil? }.map { |name, one| "#{json(name.to_s)}:#{json(one)}" }.join(',')}}"
      when Array then "[#{value.map { |one| json(one) }.join(',')}]"
      when Integer, true, false then value.to_s
      else
        text = value.to_s
        if [Encoding::US_ASCII, Encoding::BINARY].include?(text.encoding)
          text = text.dup.force_encoding('UTF-8')
        elsif text.encoding != Encoding::UTF_8
          text = text.encode('UTF-8', invalid: :replace, undef: :replace)
        end
        "\"#{text.scrub.gsub(/["\\\x00-\x1f]/) { |sign| format('\\u%04x', sign.ord) }}\""
      end
    end

    def tell(message)
      @ide.write("#{json(message)}\n")
    rescue IOError, SystemCallError
      nil
    end

    # ---- Hearing ----

    def listen(begun)
      while (line = @ide.gets)
        said = line.chomp.force_encoding('UTF-8').split("\t", -1)
        said.map! { |part| part.gsub(/%(\h\h)/) { $1.hex.chr } }
        case said[0]
        when 'clear' then clear(said[1])
        when 'break' then set(said[1], said[2].to_i, said[3], said[4], said[5].to_i)
        when 'exceptions'
          @raised = said[1].split(',').include?('raised')
          turn(@raises, @raised)
        when 'pause' then @pausing = true
        when 'done' then follow
        when 'go'
          begun ? begun.push(true) : @commands.push(said)
          begun = nil
        when 'stack', 'scopes', 'variables', 'evaluate' then @commands.push(said)
        end
      end
    rescue IOError, SystemCallError
      nil
    ensure
      # Without the IDE the program runs on by itself.
      [@calls, @raises, @line].each { |one| turn(one, false) }
      @gone = true
      begun&.push(true)
      @commands.push(%w[go on])
    end

    # ---- Files and breakpoints ----

    # By its bytes: without a locale Ruby takes a path with other signs for broken. On Windows
    # one file has many: with either slash, in any case, and with `\\?\` before it.
    def full(path)
      @names[path] ||= begin
        whole = File.expand_path(WINDOWS ? path.sub(%r{\A[\\/]{2}\?[\\/]}, '') : path)
        whole = File.realpath(whole) if File.exist?(whole)
        whole = whole.encode('UTF-8', invalid: :replace, undef: :replace).downcase if WINDOWS
        whole.b
      end
    end

    # The path of `file` as the IDE writes it.
    def written(file)
      whole = File.expand_path(file)
      WINDOWS ? whole.tr('/', '\\') : whole
    end

    def libraries
      @libraries ||= [
        RbConfig::CONFIG.values_at('rubylibdir', 'sitedir', 'vendordir'),
        defined?(Gem) ? Gem.path : [],
      ].flatten.compact.map { |dir| "#{full(dir)}/".b }
    end

    # Whether the file is the project's, not Ruby's or a gem's.
    def mine?(path)
      return @mine[path] if @mine.key?(path)

      @mine[path] = path != __FILE__ && !path.start_with?('<', '(') && path != '-e' && libraries.none? { |dir| full(path).start_with?(dir) }
    end

    def clear(path)
      gone = @breakpoints.delete(full(path)) || {}
      gone.each_key { |line| @lines[line] -= 1 }
    end

    # The lines of the code that Ruby tells a trace of.
    def runs(code, lines = [])
      code.trace_points.each { |line, event| lines << line if event == :line }
      code.each_child { |child| runs(child, lines) }
      lines
    end

    def set(path, line, condition, message, id)
      asked = line
      begin
        verbose, $VERBOSE = $VERBOSE, nil
        line = runs(RubyVM::InstructionSequence.compile_file(path)).select { |one| one >= line }.min || line
      rescue SyntaxError, StandardError
        nil
      ensure
        $VERBOSE = verbose
      end
      own = (@breakpoints[full(path)] ||= {})
      @lines[line] += 1 unless own.key?(line)
      own[line] = [condition, message]
      tell(event: 'moved', id: id, line: line) if line != asked
    end

    # ---- The trace ----

    # Lines are followed only while there is something to stop at: it makes the program slower.
    def follow
      wanted = @step || @pausing || !@breakpoints.empty?
      turn(@line, wanted && !@gone)
    end

    # An older Ruby would tell twice of what is enabled twice.
    def turn(trace, on)
      return if trace.enabled? == (on ? true : false)

      on ? trace.enable : trace.disable
    end

    def trace
      kinds = { call: :call, b_call: :block, class: :class }
      @calls = TracePoint.new(:call, :b_call, :class, :return, :b_return, :end) do |at|
        path = at.path
        next unless mine?(path)

        stack = (Thread.current[:devforge_debugger] ||= [])
        if (kind = kinds[at.event])
          stack.push(Entry.new(kind, at.method_id, path, at.lineno, at.binding))
        else
          stack.pop
          stop('step', nil, true) if @step && @step.how == 'out' && @step.thread == Thread.current && caller.size == @step.depth
        end
      end
      @raises = TracePoint.new(:raise) do |at|
        raised = at.raised_exception
        path = at.path
        # Some of what Ruby itself brings is written in Ruby: what called it is meant.
        inner = path.start_with?('<internal:')
        path = caller_locations(1).map(&:path).find { |one| !one.start_with?('<internal:') && one != __FILE__ } if inner
        # Raised again where it is handled.
        next if !path || !mine?(path) || raised.equal?(@last)

        @last = raised
        stop('exception', inner ? nil : at.binding, false, "#{raised.class}: #{raised.message}")
      end
      @line = TracePoint.new(:line) do |at|
        next unless @step || @pausing || @lines[at.lineno].positive?
        next if Thread.current == @listener

        path = at.path
        if @lines[at.lineno].positive? && hit(path, at)
          stop('breakpoint', at.binding)
        elsif @pausing && mine?(path)
          stop('pause', at.binding)
        elsif @step && @step.thread == Thread.current && (mine?(path) || path == @step.path) && stepped
          stop('step', at.binding)
        end
      end
    end

    def stepped
      return true if @step.how == 'into'

      # Without this method.
      now = caller.size - 1
      now < @step.depth || (@step.how == 'over' && now == @step.depth)
    end

    def hit(path, at)
      return false if path.start_with?('<') || !(own = @breakpoints[full(path)])

      condition, message = own[at.lineno]
      return false unless condition
      return false unless condition.empty? || quietly { at.binding.eval(condition) }
      return true if message.empty?

      line = message.gsub(/\{([^{}]*)\}/) do
        text = $1
        begin
          at.binding.eval(text).to_s
        rescue ScriptError, StandardError => e
          "<#{e.message}>"
        end
      end
      $stdout.puts line
      $stdout.flush
      false
    end

    def quietly
      yield
    rescue ScriptError, StandardError
      nil
    end

    # ---- Where the program is stopped ----

    # Called by what a trace calls. `left` is whether the innermost method just ends, so that the
    # one that called it is what is looked at.
    def stop(reason, binding, left = false, text = nil)
      return if @gone

      @stops.synchronize do
        places = caller_locations(1)
        places = places.drop(places.rindex { |place| place.path == __FILE__ } + 1)
        places.shift if left
        @pausing = false
        @step = nil
        $stdout.flush
        frames = stack(places, binding)
        return if frames.empty?

        @references = []
        tell(event: 'stopped', reason: reason, text: text)
        loop do
          said = @commands.pop
          if said[0] == 'go'
            @step = Step.new(said[1], places.size, Thread.current, frames[0].path) unless said[1] == 'on' || @gone
            break
          end
          answer(said, frames)
        end
        @references = []
        follow
      end
    end

    def matches?(entry, place)
      return false unless entry && entry.path == place.path

      label = place.label
      case entry.kind
      when :block then label.start_with?('block ')
      when :class then label =~ /\A<(class|module):|\Asingleton class/
      else !label.start_with?('block ', '<', 'rescue in ', 'ensure in ') && place.base_label == entry.name.to_s
      end
    end

    def stack(places, binding)
      entries = (Thread.current[:devforge_debugger] || []).reverse
      frames = []
      before = nil
      places.each_with_index do |place, index|
        next if place.path.start_with?('<internal:')

        # A method made from a block is told of twice.
        if !matches?(entries[0], place) && entries[0]&.kind == :call && before&.kind == :block && before.line == entries[0].line && matches?(entries[1], place)
          entries.shift
        end
        entry = matches?(entries[0], place) ? entries.shift : nil
        before = entry if entry
        after = places[index + 1]
        # What is written in C is told of with the place that calls it.
        next if !entry && after && after.path == place.path && after.lineno == place.lineno && !place.label.start_with?('<')

        inside = entry&.binding
        inside ||= TOPLEVEL_BINDING if place.label == '<main>'
        inside = binding if frames.empty? && binding
        frames << Frame.new(place.label, place.path, place.lineno, inside)
      end
      frames
    end

    # ---- Values ----

    def refer(what)
      @references << what
      @references.size
    end

    def shown(value)
      text = value.inspect.to_s
      text.size > 2000 ? "#{text[0, 2000]}…" : text
    rescue ScriptError, StandardError
      '#<?>'
    end

    def variable(name, value, path)
      inside = case value
               when Array, Hash, Struct then !value.empty?
               when String, Symbol, Numeric, nil, true, false, Module then false
               else value.instance_variables.any?
               end
      { name: name, value: shown(value), type: Object.instance_method(:class).bind(value).call.to_s, variablesReference: inside ? refer([value, path]) : 0, evaluateName: path }
    rescue StandardError
      { name: name, value: shown(value), type: '', variablesReference: 0, evaluateName: path }
    end

    def look_into(value, path)
      all = []
      case value
      when Array
        value.first(MOST).each_with_index { |one, at| all << variable("[#{at}]", one, path && "#{path}[#{at}]") }
      when Hash
        value.first(MOST).each do |key, one|
          simple = [String, Symbol, Integer].any? { |type| key.instance_of?(type) }
          all << variable("[#{shown(key)}]", one, path && simple && "#{path}[#{shown(key)}]" || nil)
        end
      when Struct
        value.each_pair { |name, one| all << variable(name.to_s, one, path && "#{path}.#{name}") }
      end
      all << { name: '…', value: '', type: '', variablesReference: 0 } if (value.is_a?(Array) || value.is_a?(Hash)) && value.size > MOST
      value.instance_variables.each do |name|
        inside = path && (path == 'self' ? name.to_s : "#{path}.instance_variable_get(:#{name})")
        all << variable(name.to_s, value.instance_variable_get(name), inside)
      end
      all
    end

    def scopes(frame)
      return [] unless frame&.binding

      all = [{ name: 'Local', variablesReference: refer(frame.binding), expensive: false }]
      all << { name: 'Global', variablesReference: refer(:globals), expensive: true }
    end

    def variables(what)
      case what
      when Binding
        names = what.local_variables.reject { |name| name.to_s.start_with?('_') && name.size <= 2 }
        [variable('self', what.receiver, 'self')] + names.map { |name| variable(name.to_s, what.local_variable_get(name), name.to_s) }
      when :globals
        verbose, $VERBOSE = $VERBOSE, nil
        all = global_variables.sort.map { |name| variable(name.to_s, quietly { TOPLEVEL_BINDING.eval(name.to_s) }, name.to_s) }
        $VERBOSE = verbose
        all
      when Array then look_into(*what)
      else []
      end
    end

    def answer(said, frames)
      id = said[1].to_i
      all = case said[0]
            when 'stack'
              frames.each_with_index.map do |frame, at|
                file = frame.path unless frame.path.start_with?('<', '(') || frame.path == '-e'
                { id: at + 1, name: frame.name, line: frame.line, column: 1, path: file && written(file), source: frame.path }
              end
            when 'scopes' then scopes(frames[said[2].to_i - 1])
            when 'variables' then variables(@references[said[2].to_i - 1])
            else
              frame = said[2].to_i.positive? ? frames[said[2].to_i - 1] : nil
              value = (frame&.binding || TOPLEVEL_BINDING).eval(said[3], '(expression)', 1)
              one = variable('', value, said[3] =~ /\A[a-z_@$][\w.]*\z/ ? said[3] : nil)
              return tell(id: id, body: { result: one[:value], type: one[:type], variablesReference: one[:variablesReference] })
            end
      tell(id: id, body: { all: all })
    rescue ScriptError, StandardError => e
      tell(id: id, error: "#{e.class}: #{e.message.lines.first.to_s.strip}")
    end
  end

  start
end
