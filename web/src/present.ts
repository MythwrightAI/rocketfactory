// The shader that shows the worker's last frame on the surface's canvas (host M1), written once for each rung of the
// ladder, as moon glass's GPU primitives ask (its decision 0008). The frame was drawn for the view of a moment ago;
// it is placed where that view's pixels stand in the view now, so a pan or a zoom moves at once and the next frame
// only sharpens it. Outside the frame, and under its transparent pixels, the ground.
//
// u = [offset.x, offset.y, span.x, span.y, ground.r, ground.g, ground.b, 1]: a pixel at the canvas's uv shows the
// frame at `offset + uv * span` (the frame's own uv), nearest; ground in 0 to 1.

import { shader } from 'moonglass/src/gpu/index.ts';

export const present = shader({
  name: 'rocketfactory.present',
  inputs: 1,
  uniforms: 8,
  wgsl: /* wgsl */ `
struct U { offset: vec2f, span: vec2f, ground: vec4f };
@group(0) @binding(0) var<uniform> u: U;
@group(0) @binding(1) var s: sampler;
@group(0) @binding(2) var input0: texture_2d<f32>;
@fragment fn fs(@location(0) uv: vec2f) -> @location(0) vec4f {
  let at = u.offset + uv * u.span;
  let c = textureSampleLevel(input0, s, clamp(at, vec2f(0.0), vec2f(1.0)), 0.0);
  let inside = all(at >= vec2f(0.0)) && all(at <= vec2f(1.0));
  let a = select(0.0, c.a, inside);
  return vec4f(mix(u.ground.rgb, c.rgb, a), 1.0);
}`,
  glsl: `#version 300 es
precision highp float;
uniform U { vec2 offset; vec2 span; vec4 ground; } u;
uniform sampler2D input0;
in vec2 uv;
out vec4 colour;
void main() {
  vec2 at = u.offset + uv * u.span;
  vec4 c = texture(input0, clamp(at, vec2(0.0), vec2(1.0)));
  float a = (at.x >= 0.0 && at.y >= 0.0 && at.x <= 1.0 && at.y <= 1.0) ? c.a : 0.0;
  colour = vec4(mix(u.ground.rgb, c.rgb, a), 1.0);
}`,
  canvas2d: (pass) => {
    const [ox, oy, sx, sy, r, g, b] = pass.u as unknown as number[];
    pass.ctx.fillStyle = `rgb(${Math.round(r! * 255)}, ${Math.round(g! * 255)}, ${Math.round(b! * 255)})`;
    pass.ctx.fillRect(0, 0, pass.width, pass.height);
    // The frame's uv 0 stands at the canvas's uv -offset / span, and its uv 1 at (1 - offset) / span.
    const [x0, y0] = [(-ox! / sx!) * pass.width, (-oy! / sy!) * pass.height];
    pass.ctx.imageSmoothingEnabled = false;
    pass.ctx.drawImage(pass.inputs[0]!, x0, y0, pass.width / sx!, pass.height / sy!);
  },
});
