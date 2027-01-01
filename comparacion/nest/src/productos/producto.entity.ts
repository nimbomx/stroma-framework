import { Column, Entity, JoinColumn, ManyToOne, PrimaryGeneratedColumn } from 'typeorm';

@Entity('categorias')
export class Categoria {
  @PrimaryGeneratedColumn({ type: 'bigint' })
  id: number;

  @Column('text')
  nombre: string;
}

@Entity('productos')
export class Producto {
  @PrimaryGeneratedColumn({ type: 'bigint' })
  id: number;

  @Column('text')
  nombre: string;

  @Column('text')
  descripcion: string;

  @Column('bigint')
  precio: number;

  @Column('bigint')
  existencias: number;

  @ManyToOne(() => Categoria)
  @JoinColumn({ name: 'categoria_id' })
  categoria: Categoria;
}
