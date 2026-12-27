# Writes what this Ruby brings, as declarations. The IDE reads them for completion.
$VERBOSE = nil
def df_params(method)
  signs = { rest: '*', keyrest: '**', block: '&' }
  method.parameters.each_with_index.map do |(kind, name), at|
    name = "arg#{at + 1}" unless name.to_s =~ /\A[a-z_]\w*\z/
    "#{signs[kind]}#{name}#{':' if %i[key keyreq].include?(kind)}#{' = nil' if kind == :opt}"
  end.join(', ')
rescue StandardError
  ''
end

def df_method(name, method, own = '')
  return unless name =~ /\A[a-z]\w*[?!]?\z/

  params = df_params(method)
  puts "  def #{own}#{name}#{"(#{params})" unless params.empty?}", '  end'
end

classes = Object.constants.sort.map { |name| [name, (Object.const_get(name) rescue nil)] }
classes = classes.select { |name, it| it.is_a?(Module) && it.name == name.to_s && name.to_s !~ /\A(RbConfig|DidYouMean|Gem|ErrorHighlight|SyntaxSuggest)\z/ }
nested = classes.flat_map do |_, it|
  it.constants(false).sort.map { |name| (it.const_get(name) rescue nil) }.select { |inner| inner.is_a?(Module) && inner.name.to_s.start_with?("#{it.name}::") }
end
puts '# devforge'
(classes.map(&:last) + nested).uniq.each do |it|
  if it.is_a?(Class)
    puts "class #{it.name}#{" < #{it.superclass.name}" if it.superclass && it.superclass.name}"
  else
    puts "module #{it.name}"
  end
  its = it.included_modules - (it.is_a?(Class) && it.superclass ? it.superclass.included_modules : [])
  its.each { |mixed| puts "  include #{mixed.name}" if mixed.name }
  it.constants(false).sort.each do |name|
    puts "  #{name} = nil" unless (it.const_get(name) rescue nil).is_a?(Module)
  end
  it.instance_methods(false).sort.each { |name| df_method(name, it.instance_method(name)) }
  df_method(:initialize, it.instance_method(:initialize)) if it.is_a?(Class) && it.private_instance_methods(false).include?(:initialize)
  it.singleton_methods(false).sort.each { |name| df_method(name, it.method(name), 'self.') }
  puts 'end'
end
Kernel.private_instance_methods(false).sort.each { |name| df_method(name, Kernel.instance_method(name)) }
