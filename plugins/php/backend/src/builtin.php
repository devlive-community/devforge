<?php
// Writes what this PHP brings, as declarations. The IDE reads them for completion.
function df_type($t) { return $t === null ? '' : ': ' . $t; }
function df_params($f) {
    $out = [];
    foreach ($f->getParameters() as $p) {
        $out[] = trim(($p->hasType() ? $p->getType() . ' ' : '') . ($p->isVariadic() ? '...' : '') . '$' . $p->getName());
    }
    return implode(', ', $out);
}
function df_given($f) {
    if ($f->hasReturnType()) return $f->getReturnType();
    return method_exists($f, 'getTentativeReturnType') ? $f->getTentativeReturnType() : null;
}
function df_abs($names) { return implode(', ', array_map(function ($n) { return '\\' . $n; }, $names)); }
$spaces = [];
foreach (get_defined_functions()['internal'] as $name) {
    $f = new ReflectionFunction($name);
    $spaces[$f->getNamespaceName()][] = 'function ' . $f->getShortName() . '(' . df_params($f) . ')' . df_type(df_given($f)) . ' {}';
}
foreach (array_merge(get_declared_classes(), get_declared_interfaces()) as $name) {
    $c = new ReflectionClass($name);
    if (!$c->isInternal()) continue;
    $kind = $c->isInterface() ? 'interface' : 'class';
    $line = $kind . ' ' . $c->getShortName();
    $parent = $c->getParentClass();
    $faces = $c->getInterfaceNames();
    if ($parent) $line .= ' extends \\' . $parent->getName();
    if ($faces) $line .= ($c->isInterface() ? ' extends ' : ' implements ') . df_abs($faces);
    $line .= " {\n";
    foreach ($c->getReflectionConstants() as $k) {
        if ($k->getDeclaringClass()->getName() === $name && !$k->isPrivate()) $line .= '  const ' . $k->getName() . " = 0;\n";
    }
    foreach ($c->getProperties() as $p) {
        if ($p->getDeclaringClass()->getName() !== $name || $p->isPrivate()) continue;
        $type = method_exists($p, 'hasType') && $p->hasType() ? $p->getType() . ' ' : '';
        $line .= '  ' . ($p->isProtected() ? 'protected ' : 'public ') . ($p->isStatic() ? 'static ' : '') . $type . '$' . $p->getName() . ";\n";
    }
    foreach ($c->getMethods() as $m) {
        if ($m->getDeclaringClass()->getName() !== $name || $m->isPrivate()) continue;
        $line .= '  ' . ($m->isProtected() ? 'protected ' : 'public ') . ($m->isStatic() ? 'static ' : '') . 'function ' . $m->getName() . '(' . df_params($m) . ')' . df_type(df_given($m)) . ";\n";
    }
    $spaces[$c->getNamespaceName()][] = $line . '}';
}
echo "<?php\n";
foreach ($spaces as $space => $lines) echo 'namespace ' . $space . " {\n" . implode("\n", $lines) . "\n}\n";
