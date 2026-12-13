//! Types as class files write them: descriptors (`(ILjava/lang/String;)V`) and generic
//! signatures (`<T:Ljava/lang/Object;>(TT;)Ljava/util/List<+TT;>;`), JVMS 4.3 and 4.7.9.1.
//! Class names stay internal (`java/util/Map`); nested classes of a generic outer class are
//! the segments of a [`ClassType`].

use devforge_base::Result;

use crate::reader::malformed;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum BaseType {
    Byte,
    Char,
    Double,
    Float,
    Int,
    Long,
    Short,
    Boolean,
    Void,
}

impl BaseType {
    fn of(byte: u8) -> Option<Self> {
        Some(match byte {
            b'B' => Self::Byte,
            b'C' => Self::Char,
            b'D' => Self::Double,
            b'F' => Self::Float,
            b'I' => Self::Int,
            b'J' => Self::Long,
            b'S' => Self::Short,
            b'Z' => Self::Boolean,
            b'V' => Self::Void,
            _ => return None,
        })
    }

    /// The keyword of the type in Java source.
    pub fn keyword(self) -> &'static str {
        match self {
            Self::Byte => "byte",
            Self::Char => "char",
            Self::Double => "double",
            Self::Float => "float",
            Self::Int => "int",
            Self::Long => "long",
            Self::Short => "short",
            Self::Boolean => "boolean",
            Self::Void => "void",
        }
    }
}

/// A type: of a descriptor, which holds no type arguments or variables, or of a signature.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum JavaType {
    Base(BaseType),
    Class(ClassType),
    Variable(String),
    Array(Box<JavaType>),
}

/// A class type: its segments, the first named with its package (`java/util/Map`), each later
/// one a nested class (`Entry`), each with its type arguments.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct ClassType {
    pub segments: Vec<ClassSegment>,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct ClassSegment {
    pub name: String,
    pub arguments: Vec<TypeArgument>,
}

impl ClassType {
    /// The plain class of `internal` name.
    pub fn named(internal: &str) -> Self {
        Self {
            segments: vec![ClassSegment {
                name: internal.to_string(),
                arguments: Vec::new(),
            }],
        }
    }

    /// The internal name of the class (`java/util/Map$Entry`).
    pub fn internal_name(&self) -> String {
        let names: Vec<&str> = self.segments.iter().map(|s| s.name.as_str()).collect();
        names.join("$")
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum TypeArgument {
    /// `?`
    Any,
    Exact(JavaType),
    /// `? extends`
    Extends(JavaType),
    /// `? super`
    Super(JavaType),
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct TypeParameter {
    pub name: String,
    /// The class bound, none when only interfaces bound it (`<T::Ljava/lang/Comparable;>`).
    pub class_bound: Option<JavaType>,
    pub interface_bounds: Vec<JavaType>,
}

/// A method's parameter types and return type, from its descriptor.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct MethodDescriptor {
    pub parameters: Vec<JavaType>,
    pub return_type: JavaType,
}

/// The `Signature` of a class.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct ClassSignature {
    pub type_parameters: Vec<TypeParameter>,
    pub superclass: ClassType,
    pub interfaces: Vec<ClassType>,
}

/// The `Signature` of a method.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct MethodSignature {
    pub type_parameters: Vec<TypeParameter>,
    pub parameters: Vec<JavaType>,
    pub return_type: JavaType,
    pub throws: Vec<JavaType>,
}

/// The type of a field descriptor (`[Ljava/lang/String;`).
pub fn field_descriptor(text: &str) -> Result<JavaType> {
    let mut parser = Parser::new(text, false);
    let found = parser.field_type()?;
    parser.end()?;
    Ok(found)
}

/// The types of a method descriptor (`(IJ)V`).
pub fn method_descriptor(text: &str) -> Result<MethodDescriptor> {
    let mut parser = Parser::new(text, false);
    let (parameters, return_type) = parser.method_types()?;
    parser.end()?;
    Ok(MethodDescriptor {
        parameters,
        return_type,
    })
}

/// The generic signature of a class.
pub fn class_signature(text: &str) -> Result<ClassSignature> {
    let mut parser = Parser::new(text, true);
    let type_parameters = parser.type_parameters()?;
    let superclass = parser.class_type()?;
    let mut interfaces = Vec::new();
    while !parser.done() {
        interfaces.push(parser.class_type()?);
    }
    Ok(ClassSignature {
        type_parameters,
        superclass,
        interfaces,
    })
}

/// The generic signature of a method.
pub fn method_signature(text: &str) -> Result<MethodSignature> {
    let mut parser = Parser::new(text, true);
    let type_parameters = parser.type_parameters()?;
    let (parameters, return_type) = parser.method_types()?;
    let mut throws = Vec::new();
    while parser.eat(b'^') {
        throws.push(parser.reference_type()?);
    }
    parser.end()?;
    Ok(MethodSignature {
        type_parameters,
        parameters,
        return_type,
        throws,
    })
}

/// The generic signature of a field or record component.
pub fn field_signature(text: &str) -> Result<JavaType> {
    let mut parser = Parser::new(text, true);
    let found = parser.reference_type()?;
    parser.end()?;
    Ok(found)
}

struct Parser<'a> {
    text: &'a str,
    at: usize,
    /// Whether type arguments and variables may appear.
    generic: bool,
}

impl<'a> Parser<'a> {
    fn new(text: &'a str, generic: bool) -> Self {
        Self {
            text,
            at: 0,
            generic,
        }
    }

    fn peek(&self) -> Option<u8> {
        self.text.as_bytes().get(self.at).copied()
    }

    fn done(&self) -> bool {
        self.at >= self.text.len()
    }

    fn end(&self) -> Result<()> {
        if self.done() {
            Ok(())
        } else {
            Err(malformed("signature"))
        }
    }

    fn eat(&mut self, byte: u8) -> bool {
        if self.peek() == Some(byte) {
            self.at += 1;
            true
        } else {
            false
        }
    }

    fn expect(&mut self, byte: u8) -> Result<()> {
        if self.eat(byte) {
            Ok(())
        } else {
            Err(malformed("signature"))
        }
    }

    /// An identifier, up to one of `.;[/<>:`.
    fn identifier(&mut self) -> Result<&'a str> {
        let start = self.at;
        while let Some(byte) = self.peek() {
            if b".;[/<>:".contains(&byte) {
                break;
            }
            self.at += 1;
        }
        if self.at == start {
            return Err(malformed("signature"));
        }
        Ok(&self.text[start..self.at])
    }

    fn type_parameters(&mut self) -> Result<Vec<TypeParameter>> {
        let mut parameters = Vec::new();
        if !self.eat(b'<') {
            return Ok(parameters);
        }
        while !self.eat(b'>') {
            let name = self.identifier()?.to_string();
            self.expect(b':')?;
            let class_bound = match self.peek() {
                Some(b'L' | b'T' | b'[') => Some(self.reference_type()?),
                _ => None,
            };
            let mut interface_bounds = Vec::new();
            while self.eat(b':') {
                interface_bounds.push(self.reference_type()?);
            }
            parameters.push(TypeParameter {
                name,
                class_bound,
                interface_bounds,
            });
        }
        if parameters.is_empty() {
            return Err(malformed("signature"));
        }
        Ok(parameters)
    }

    fn method_types(&mut self) -> Result<(Vec<JavaType>, JavaType)> {
        self.expect(b'(')?;
        let mut parameters = Vec::new();
        while !self.eat(b')') {
            parameters.push(self.field_type()?);
        }
        let return_type = if self.eat(b'V') {
            JavaType::Base(BaseType::Void)
        } else {
            self.field_type()?
        };
        Ok((parameters, return_type))
    }

    /// A type of a field: a base type or a reference type.
    fn field_type(&mut self) -> Result<JavaType> {
        match self.peek().and_then(BaseType::of) {
            Some(BaseType::Void) | None => self.reference_type(),
            Some(base) => {
                self.at += 1;
                Ok(JavaType::Base(base))
            }
        }
    }

    fn reference_type(&mut self) -> Result<JavaType> {
        match self.peek() {
            Some(b'L') => Ok(JavaType::Class(self.class_type()?)),
            Some(b'T') if self.generic => {
                self.at += 1;
                let name = self.identifier()?.to_string();
                self.expect(b';')?;
                Ok(JavaType::Variable(name))
            }
            Some(b'[') => {
                self.at += 1;
                Ok(JavaType::Array(Box::new(self.field_type()?)))
            }
            _ => Err(malformed("signature")),
        }
    }

    fn class_type(&mut self) -> Result<ClassType> {
        self.expect(b'L')?;
        // The package and the first class, joined by `/`.
        let start = self.at;
        loop {
            self.identifier()?;
            if !self.eat(b'/') {
                break;
            }
        }
        let mut segments = vec![ClassSegment {
            name: self.text[start..self.at].to_string(),
            arguments: self.type_arguments()?,
        }];
        while self.eat(b'.') {
            let name = self.identifier()?.to_string();
            let arguments = self.type_arguments()?;
            segments.push(ClassSegment { name, arguments });
        }
        self.expect(b';')?;
        Ok(ClassType { segments })
    }

    fn type_arguments(&mut self) -> Result<Vec<TypeArgument>> {
        let mut arguments = Vec::new();
        if !self.generic || !self.eat(b'<') {
            return Ok(arguments);
        }
        while !self.eat(b'>') {
            arguments.push(match self.peek() {
                Some(b'*') => {
                    self.at += 1;
                    TypeArgument::Any
                }
                Some(b'+') => {
                    self.at += 1;
                    TypeArgument::Extends(self.reference_type()?)
                }
                Some(b'-') => {
                    self.at += 1;
                    TypeArgument::Super(self.reference_type()?)
                }
                _ => TypeArgument::Exact(self.reference_type()?),
            });
        }
        if arguments.is_empty() {
            return Err(malformed("signature"));
        }
        Ok(arguments)
    }
}
