import { Injectable, NotFoundException } from '@nestjs/common';
import { InjectRepository } from '@nestjs/typeorm';
import { DataSource, Repository } from 'typeorm';
import { Producto } from './producto.entity.js';

export interface Fila {
  id: number;
  nombre: string;
  descripcion: string;
  precio: number;
  existencias: number;
  categoria: string;
}

const CAMPOS = 'SELECT p.id, p.nombre, p.descripcion, p.precio, p.existencias, c.nombre AS categoria FROM productos p JOIN categorias c ON c.id = p.categoria_id';

@Injectable()
export class ProductosService {
  constructor(
    private readonly base: DataSource,
    @InjectRepository(Producto) private readonly productos: Repository<Producto>,
  ) {}

  lista(pagina: number): Promise<Fila[]> {
    return this.base.query(`${CAMPOS} ORDER BY p.id LIMIT 20 OFFSET $1`, [(pagina - 1) * 20]);
  }

  async uno(id: number): Promise<Fila> {
    const [fila] = await this.base.query(`${CAMPOS} WHERE p.id = $1`, [id]);
    if (!fila) throw new NotFoundException();
    return fila;
  }

  /** The same list through entities. */
  listaOrm(pagina: number): Promise<Producto[]> {
    return this.productos.find({ relations: { categoria: true }, order: { id: 'ASC' }, take: 20, skip: (pagina - 1) * 20 });
  }

  async unoOrm(id: number): Promise<Producto> {
    const p = await this.productos.findOne({ where: { id }, relations: { categoria: true } });
    if (!p) throw new NotFoundException();
    return p;
  }
}
