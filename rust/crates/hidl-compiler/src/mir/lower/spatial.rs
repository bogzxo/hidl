//! `quat`, `mat4` and the vector functions that go with them.
//!
//! The operands of nearly every operation have one type, so a `dynamic` value
//! is checked on its way in and the operation itself stays pure. `inverse`,
//! `normalize`, `dot`, `cross`, `length` and `distance` take several types.
//! They choose at run time when nothing here says which one is meant.

use super::library::ANGLE;
use super::*;
use std::iter::Peekable;

const QUAT_MEMBERS: &str = "identity, from_euler, axis_angle, look_at and rotate_toward";
const MAT4_MEMBERS: &str = "identity, trs and perspective";

fn named(name: &str) -> Option<SpatialOp> {
    use SpatialOp as S;
    Some(match name {
        "slerp" => S::Slerp,
        "nlerp" => S::Nlerp,
        "rotate_vec3" => S::QuatRotate,
        "transform_point" => S::TransformPoint,
        "transform_vector" => S::TransformVector,
        "transpose" => S::Transpose,
        "inverse" => S::Inverse,
        "normalize" => S::Normalize,
        "dot" => S::Dot,
        "cross" => S::Cross,
        "length" => S::Length,
        "distance" => S::Distance,
        "quat.from_euler" => S::FromEuler,
        "quat.axis_angle" => S::AxisAngle,
        "quat.look_at" => S::LookAt,
        "quat.rotate_toward" => S::RotateToward,
        "mat4.trs" => S::Trs,
        "mat4.perspective" => S::Perspective,
        _ => return None,
    })
}

impl Body<'_, '_, '_> {
    /// Stop with `message` at `s`.
    pub(super) fn refuse<T>(&mut self, s: Span, message: String) -> Result<T> {
        self.at(s);
        self.cx.mismatch = Some(message);
        Err("incompatible types")
    }

    /// The built-in name `id` stands for, unless the script or its host has
    /// something else by that name.
    pub(super) fn spatial_name(&self, id: NodeId) -> Option<&'static str> {
        let &name = self.cx.builtins.get(&(self.index, id))?;
        (crate::walk::SPATIAL.contains(&name) && !self.cx.res.effects.contains(&name))
            .then_some(name)
    }

    /// `from` where `want` is needed.
    pub(super) fn not_a(&mut self, want: Type, from: Type, s: Span) -> Result<Value> {
        let written = s.text(self.file.source).unwrap_or("");
        let is_short = !written.is_empty() && !written.contains(char::is_whitespace);
        let help = match (want, from) {
            (Type::Bool, Type::List(_) | Type::Map(_) | Type::Str) if is_short => {
                &format!(" `{written}.length > 0` asks whether something is in it.")
            }
            (Type::Bool, from) if from.number() && is_short => &format!(" `{written} != 0` asks whether it is another number than 0."),
            (Type::Quat, Type::Vec4) => {
                " Four numbers are not a rotation: quat(x, y, z, w) makes one from its lanes."
            }
            (Type::Quat, Type::Vec3) => " quat.from_euler(pitch, yaw, roll) makes one from three angles.",
            (Type::Measure(Unit::Deg), from) if from.number() => {
                &crate::gameplay::in_degrees(s.text(self.file.source).unwrap_or(""))
            }
            (from, Type::Measure(Unit::Deg)) if from.number() => " Divide it by `1deg` for the number of degrees.",
            (Type::Vec3, Type::Quat) => " '.euler' has its angles in degrees.",
            (Type::Vec3, Type::Measure(Unit::Deg)) => {
                " A `rotation` in 3D is pitch, yaw and roll in degrees. For an angle write `transform.orientation = \
                 quat.axis_angle(vec3(0, 1, 0), angle)`."
            }
            (Type::Class(id), Type::Class(base)) if self.cx.module.is_a(id, base) => {
                " Where it is one, write `as` and the name of the class behind it."
            }
            // The way back loses something, so it is written out.
            (Type::Int, Type::F32 | Type::F64) => " Write `as int` behind the value to convert it.",
            (Type::F32, Type::Int | Type::F64) => " Write `as f32` behind the value to convert it.",
            _ => "",
        };
        let message = format!(
            "Expected {}, found {}.{help}",
            self.spelled(want),
            self.spelled(from),
        );
        self.refuse(s, message)
    }

    /// `a op b`, where one side is a `quat` or a `mat4` and neither is dynamic.
    pub(super) fn spatial_binary(
        &mut self,
        text: &str,
        op: Binary,
        a: Value,
        b: Value,
        s: Span,
    ) -> Result<Value> {
        use Type::{Mat4, Null, Quat, Vec3, Vec4};
        let (l, r) = (self.builder.ty(a)?, self.builder.ty(b)?);
        if matches!(op, Binary::Eq | Binary::Ne) && (l == r || l == Null || r == Null) {
            return self.emit(Op::Binary(op), &[a, b], Type::Bool, s);
        }
        let known = match (op, l, r) {
            (Binary::Mul, Quat, Quat) => Some(SpatialOp::QuatMul),
            (Binary::Mul, Quat, Vec3) => Some(SpatialOp::QuatRotate),
            (Binary::Mul, Mat4, Mat4) => Some(SpatialOp::Mat4Mul),
            (Binary::Mul, Mat4, Vec4) => Some(SpatialOp::Mat4MulVec4),
            _ => None,
        };
        if let Some(op) = known {
            let ty = op.result(&[l, r]).ok_or("operand types")?;
            return self.emit(Op::Spatial(op), &[a, b], ty, s);
        }
        let help = match (l, r) {
            (Mat4, Vec3) => "Use transform_point(m, v) or transform_vector(m, v).",
            (Vec3, Quat) => "The rotation comes first: q * v.",
            (Vec4, Mat4) => "The matrix comes first: m * v.",
            (Mat4, _) | (_, Mat4) => {
                "A mat4 has '*' with a mat4 or a vec4 on its right, '==' and '!='."
            }
            _ => {
                "A quat has '*' with a quat or a vec3 on its right, '==' and '!='. \
                 slerp and nlerp blend two."
            }
        };
        let message = format!(
            "'{text}' does not take {} and {}. {help}",
            self.spelled(l),
            self.spelled(r),
        );
        self.refuse(s, message)
    }

    /// `.name` of a `quat` or a `mat4`.
    pub(super) fn spatial_member(&mut self, v: Value, name: &str, s: Span) -> Result<Value> {
        let ty = self.builder.ty(v)?;
        let lane = ["x", "y", "z", "w"].iter().position(|&lane| lane == name);
        match (ty, lane) {
            (Type::Quat, Some(lane)) => self.emit(Op::VecLane(lane as u8), &[v], Type::F32, s),
            (Type::Quat, None) if name == "euler" => {
                self.emit(Op::Spatial(SpatialOp::ToEuler), &[v], Type::Vec3, s)
            }
            (Type::Quat, _) => {
                self.refuse(s, format!("A quat has no '{name}'. It has x, y, z, w and euler."))
            }
            _ => self.refuse(
                s,
                format!("A mat4 has no '{name}'. transform_point and '*' read its columns."),
            ),
        }
    }

    fn numbers(&mut self, lanes: [f32; 4], count: usize, s: Span) -> Result<Args> {
        lanes[..count]
            .iter()
            .map(|x| self.emit(Op::F32(x.to_bits()), &[], Type::F32, s))
            .collect()
    }

    /// The expression of a plain positional argument.
    fn spatial_argument(&mut self, name: &str, arg: NodeId) -> Result<NodeId> {
        let arg = &self.file.ast.nodes[arg];
        match arg.children.as_slice() {
            &[value] if arg.name.is_none() => Ok(value),
            _ => self.refuse(arg.span, format!("{name} takes its arguments by position.")),
        }
    }

    /// An argument that has to be a `want`. A number of another width becomes
    /// an `f32`, as it does for the lanes of a `vec3`.
    fn spatial_operand(&mut self, name: &str, arg: NodeId, want: Type) -> Result<Value> {
        let id = self.spatial_argument(name, arg)?;
        let s = self.file.ast.nodes[id].span;
        let value = self.contextual(id, Some(want))?;
        let from = self.builder.ty(value)?;
        if from == want {
            Ok(value)
        } else if want == Type::F32 && (from.number() || from == Type::Dynamic) {
            self.emit(Op::CastNum, &[value], want, s)
        } else if from == Type::Dynamic {
            self.coerce(value, want, s)
        } else {
            self.not_a(want, from, s)
        }
    }

    /// An argument that has to be an angle, as the number of degrees the engine counts in.
    fn spatial_angle(&mut self, name: &str, arg: NodeId) -> Result<Value> {
        let id = self.spatial_argument(name, arg)?;
        let s = self.file.ast.nodes[id].span;
        let value = self.expr(id, None)?;
        let value = self.coerce(value, ANGLE, s)?;
        // Those that are written out and `n * 1deg` have the number already.
        let of = |v: Value| match self.builder.made(v) {
            Some((Op::Measure(bits), _)) => Some(f64::from_bits(*bits)),
            _ => None,
        };
        if let Some(degrees) = of(value) {
            return self.emit(Op::F32((degrees as f32).to_bits()), &[], Type::F32, s);
        }
        let plain = match self.builder.made(value) {
            Some((Op::Binary(Binary::Mul), args)) => match args[..] {
                [n, unit] | [unit, n] if of(unit) == Some(1.0) => Some(n),
                _ => None,
            },
            _ => None,
        };
        let degrees = match plain {
            Some(n) => n,
            None => {
                let one = self.emit(Op::Measure(1.0_f64.to_bits()), &[], ANGLE, s)?;
                self.emit(Op::Binary(Binary::Div), &[value, one], Type::F64, s)?
            }
        };
        self.as_float(degrees, Type::F32, s)
    }

    /// `quat…`, `mat4…` or one of the functions, from the name at `id` to the
    /// end of its call.
    pub(super) fn spatial(
        &mut self,
        root: &str,
        id: NodeId,
        chain: &mut Peekable<impl Iterator<Item = NodeId>>,
    ) -> Result<Value> {
        let ast = &self.file.ast;
        let mut name = root.to_owned();
        let mut last = &ast.nodes[id];
        let of_type = matches!(root, "quat" | "mat4");
        if of_type
            && let Some(&next) = chain.peek()
            && ast.nodes[next].kind == N::Member
        {
            chain.next();
            last = &ast.nodes[next];
            let member = last
                .name
                .and_then(|s| s.text(self.file.source))
                .ok_or("missing member")?;
            match (root, member) {
                ("quat", "identity") => {
                    let lanes = self.numbers([0.0, 0.0, 0.0, 1.0], 4, last.span)?;
                    return self.emit(Op::Quat, &lanes, Type::Quat, last.span);
                }
                (_, "identity") => {
                    let mut columns = Args::new();
                    for i in 0..4 {
                        let lanes = std::array::from_fn(|lane| f32::from(u8::from(lane == i)));
                        let lanes = self.numbers(lanes, 4, last.span)?;
                        columns.push(self.emit(Op::Vec4, &lanes, Type::Vec4, last.span)?);
                    }
                    return self.emit(Op::Mat4, &columns, Type::Mat4, last.span);
                }
                _ => name = format!("{root}.{member}"),
            }
            if named(&name).is_none() {
                let members = if root == "quat" {
                    QUAT_MEMBERS
                } else {
                    MAT4_MEMBERS
                };
                return self.refuse(
                    last.span,
                    format!("{root} has no '{member}'. It has {members}."),
                );
            }
        }
        let Some(&next) = chain.peek().filter(|&&next| ast.nodes[next].kind == N::Call) else {
            return self.refuse(
                last.span,
                format!("'{name}' is built in and has to be called here."),
            );
        };
        chain.next();
        let s = ast.nodes[next].span;
        let args = &ast.nodes[next].children[1..];
        let Some(op) = named(&name) else {
            // The type itself: its lanes or its columns.
            let (op, ty, part) = if root == "quat" {
                (Op::Quat, Type::Quat, Type::F32)
            } else {
                (Op::Mat4, Type::Mat4, Type::Vec4)
            };
            self.spatial_count(&name, args, 4, 4, s)?;
            let parts = args
                .iter()
                .map(|&arg| self.spatial_operand(&name, arg, part))
                .collect::<Result<Args>>()?;
            return self.emit(op, &parts, ty, s);
        };
        let Some(types) = op.operands() else {
            return self.spatial_overload(&name, op, args, s);
        };
        if op == SpatialOp::FromEuler {
            if let [arg] = args[..] {
                let id = self.spatial_argument(&name, arg)?;
                let value = self.expr(id, None)?;
                if self.builder.ty(value)? == Type::Vec3 {
                    let message = "quat.from_euler takes three angles, as in `quat.from_euler(0deg, 90deg, 0deg)`. A vec3 \
                                   of degrees goes into `transform.rotation`.";
                    return self.refuse(ast.nodes[id].span, message.into());
                }
            }
            self.spatial_count(&name, args, 3, 3, s)?;
            let angles = args.iter().map(|&arg| self.spatial_angle(&name, arg)).collect::<Result<Args>>()?;
            let angles = self.emit(Op::Vec3, &angles, Type::Vec3, s)?;
            return self.emit(Op::Spatial(op), &[angles], Type::Quat, s);
        }
        let angle = match op {
            SpatialOp::RotateToward => Some(2),
            SpatialOp::AxisAngle => Some(1),
            SpatialOp::Perspective => Some(0),
            _ => None,
        };
        let fewest = types.len() - usize::from(op == SpatialOp::LookAt);
        self.spatial_count(&name, args, fewest, types.len(), s)?;
        let mut values = args
            .iter()
            .zip(types)
            .enumerate()
            .map(|(i, (&arg, &ty))| match angle == Some(i) {
                true => self.spatial_angle(&name, arg),
                false => self.spatial_operand(&name, arg, ty),
            })
            .collect::<Result<Args>>()?;
        if values.len() < types.len() {
            let up = self.numbers([0.0, 1.0, 0.0, 0.0], 3, s)?;
            values.push(self.emit(Op::Vec3, &up, Type::Vec3, s)?);
        }
        let ty = op.result(types).ok_or("operand types")?;
        self.emit(Op::Spatial(op), &values, ty, s)
    }

    fn spatial_count(
        &mut self,
        name: &str,
        args: &[NodeId],
        fewest: usize,
        most: usize,
        s: Span,
    ) -> Result<()> {
        if (fewest..=most).contains(&args.len()) {
            return Ok(());
        }
        let count = if fewest == most {
            most.to_string()
        } else {
            format!("{fewest} or {most}")
        };
        let plural = if most == 1 { "" } else { "s" };
        let found = args.len();
        self.refuse(s, format!("{name} takes {count} argument{plural}, found {found}."))
    }

    /// A function whose operands may have one of several types.
    fn spatial_overload(
        &mut self,
        name: &str,
        op: SpatialOp,
        args: &[NodeId],
        s: Span,
    ) -> Result<Value> {
        use SpatialOp as S;
        let count = if matches!(op, S::Dot | S::Cross | S::Distance) { 2 } else { 1 };
        self.spatial_count(name, args, count, count, s)?;
        let mut values = Args::new();
        for &arg in args {
            let id = self.spatial_argument(name, arg)?;
            values.push(self.expr(id, None)?);
        }
        let mut types = values
            .iter()
            .map(|&v| self.builder.ty(v))
            .collect::<Result<Vec<_>>>()?;
        // One operand with a type says what the other one has to be.
        if let Some(&known) = types.iter().find(|&&t| t != Type::Dynamic) {
            for (value, ty) in values.iter_mut().zip(&mut types) {
                if *ty == Type::Dynamic && (known.is_vec() || known.spatial()) {
                    *value = self.coerce(*value, known, s)?;
                    *ty = known;
                }
            }
        }
        if let Some(ty) = op.result(&types) {
            return self.emit(Op::Spatial(op), &values, ty, s);
        }
        let wants = match op {
            S::Inverse => "a quat or a mat4",
            S::Normalize => "a vector or a quat",
            S::Dot => "two vectors of one width, or two quats",
            S::Cross => "two vec3 or two vec2",
            S::Length => "a vector",
            _ => "two vectors of one width",
        };
        let found = types
            .iter()
            .map(|&t| self.spelled(t))
            .collect::<Vec<_>>()
            .join(" and ");
        self.refuse(s, format!("{name} takes {wants}, found {found}."))
    }
}
